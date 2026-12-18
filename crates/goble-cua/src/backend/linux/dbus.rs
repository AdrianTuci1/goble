//! Minimal pure-Rust D-Bus client (little-endian, unix socket) used for AT-SPI
//! and xdg-desktop-portal probes. No unsafe code and no system libdbus.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{IoSlice, IoSliceMut, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use nix::sys::socket::{
    recvmsg, sendmsg, ControlMessage, ControlMessageOwned, MsgFlags,
};
use nix::unistd::close as close_fd;

use crate::error::{CuaError, CuaResult};

/// An owned file descriptor received over D-Bus (SCM_RIGHTS). Dropping it
/// closes the descriptor, matching an OwnedFd's lifetime without requiring an
/// unsafe `from_raw_fd` conversion in this crate.
#[derive(Debug)]
pub struct ReceivedFd {
    raw: RawFd,
}

impl ReceivedFd {
    fn new(raw: RawFd) -> Self {
        Self { raw }
    }

    pub fn as_raw_fd(&self) -> RawFd {
        self.raw
    }

    /// Relinquish ownership so another owner (for example a PipeWire client)
    /// can take over the descriptor.
    pub fn into_raw_fd(mut self) -> RawFd {
        let raw = self.raw;
        self.raw = -1;
        raw
    }
}

impl Drop for ReceivedFd {
    fn drop(&mut self) {
        if self.raw >= 0 {
            let _ = close_fd(self.raw);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DbusValue {
    Byte(u8),
    Bool(bool),
    Int16(i16),
    Uint16(u16),
    Int32(i32),
    Uint32(u32),
    Int64(i64),
    Uint64(u64),
    Double(f64),
    String(String),
    ObjectPath(String),
    Signature(String),
    Array(Vec<DbusValue>),
    Struct(Vec<DbusValue>),
    Variant(Box<DbusValue>),
    DictEntry(Box<(DbusValue, DbusValue)>),
    UnixFd(u32),
}

impl DbusValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            DbusValue::String(s) | DbusValue::ObjectPath(s) | DbusValue::Signature(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            DbusValue::Uint32(v) | DbusValue::UnixFd(v) => Some(*v),
            DbusValue::Int32(v) if *v >= 0 => Some(*v as u32),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            DbusValue::Double(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_dict(&self) -> Option<Vec<(&str, &DbusValue)>> {
        let values = match self {
            DbusValue::Array(values) => values,
            _ => return None,
        };
        let mut out = Vec::with_capacity(values.len());
        for entry in values {
            let DbusValue::DictEntry(pair) = entry else {
                continue;
            };
            let Some(key) = pair.0.as_str() else {
                continue;
            };
            out.push((key, pair.1.unwrap_variant()));
        }
        Some(out)
    }
    pub fn as_fixed(&self) -> &DbusValue {
        self.unwrap_variant()
    }
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            DbusValue::Int32(v) => Some(*v),
            DbusValue::Uint32(v) if *v <= i32::MAX as u32 => Some(*v as i32),
            DbusValue::Int16(v) => Some(i32::from(*v)),
            DbusValue::Uint16(v) => Some(i32::from(*v)),
            DbusValue::Byte(v) => Some(i32::from(*v)),
            _ => None,
        }
    }
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            DbusValue::Uint64(v) => Some(*v),
            DbusValue::Uint32(v) => Some(u64::from(*v)),
            DbusValue::Int64(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            DbusValue::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[DbusValue]> {
        match self {
            DbusValue::Array(values) => Some(values),
            _ => None,
        }
    }
    pub fn as_struct(&self) -> Option<&[DbusValue]> {
        match self {
            DbusValue::Struct(values) => Some(values),
            _ => None,
        }
    }
    pub fn unwrap_variant(&self) -> &DbusValue {
        match self {
            DbusValue::Variant(inner) => inner,
            other => other,
        }
    }
}

pub fn alignment(signature: &str) -> usize {
    match signature.as_bytes().first().copied().unwrap_or(b'y') {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b's' | b'o' | b'a' | b'h' => 4,
        b'x' | b't' | b'd' => 8,
        b'(' | b'{' => 8,
        _ => 4,
    }
}

fn type_end(signature: &str, start: usize) -> CuaResult<usize> {
    let bytes = signature.as_bytes();
    let first = *bytes
        .get(start)
        .ok_or_else(|| CuaError::new("DBUS", "Truncated D-Bus signature"))?;
    match first {
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b's' | b'o' | b'g'
        | b'v' | b'h' => Ok(start + 1),
        b'a' => type_end(signature, start + 1),
        b'(' | b'{' => {
            let close = if first == b'(' { b')' } else { b'}' };
            let mut index = start + 1;
            while index < bytes.len() && bytes[index] != close {
                index = type_end(signature, index)?;
            }
            if bytes.get(index) != Some(&close) {
                return Err(CuaError::new("DBUS", "Unclosed D-Bus container signature"));
            }
            Ok(index + 1)
        }
        _ => Err(CuaError::new(
            "DBUS",
            format!("Unknown D-Bus signature byte {:?}", first as char),
        )),
    }
}

pub fn single_type(signature: &str) -> CuaResult<&str> {
    let end = type_end(signature, 0)?;
    if end != signature.len() {
        return Err(CuaError::new(
            "DBUS",
            format!("Expected one D-Bus type, got {signature:?}"),
        ));
    }
    Ok(&signature[..end])
}

/// Writer for D-Bus body/header values.
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn align(&mut self, boundary: usize) {
        while self.buf.len() % boundary != 0 {
            self.buf.push(0);
        }
    }

    pub fn write_byte(&mut self, value: u8) {
        self.buf.push(value);
    }
    pub fn write_bool(&mut self, value: bool) {
        self.align(4);
        self.buf.extend_from_slice(&(value as u32).to_le_bytes());
    }
    pub fn write_u16(&mut self, value: u16) {
        self.align(2);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_i16(&mut self, value: i16) {
        self.align(2);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_u32(&mut self, value: u32) {
        self.align(4);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_i32(&mut self, value: i32) {
        self.align(4);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_u64(&mut self, value: u64) {
        self.align(8);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_i64(&mut self, value: i64) {
        self.align(8);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_double(&mut self, value: f64) {
        self.align(8);
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    pub fn write_string(&mut self, value: &str) {
        self.align(4);
        self.buf
            .extend_from_slice(&(value.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(value.as_bytes());
        self.buf.push(0);
    }
    pub fn write_signature(&mut self, value: &str) {
        self.buf.push(value.len() as u8);
        self.buf.extend_from_slice(value.as_bytes());
        self.buf.push(0);
    }
    pub fn write_variant(&mut self, signature: &str, write_value: impl FnOnce(&mut Writer)) {
        self.write_signature(signature);
        self.align(alignment(signature));
        write_value(self);
    }
    pub fn write_array(&mut self, element_signature: &str, write_items: impl FnOnce(&mut Writer)) {
        self.align(4);
        let len_pos = self.buf.len();
        self.buf.extend_from_slice(&0u32.to_le_bytes());
        self.align(alignment(element_signature));
        let start = self.buf.len();
        write_items(self);
        let len = (self.buf.len() - start) as u32;
        self.buf[len_pos..len_pos + 4].copy_from_slice(&len.to_le_bytes());
    }
    pub fn write_struct(&mut self, fields: impl FnOnce(&mut Writer)) {
        self.align(8);
        fields(self);
    }
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], start: usize, end: usize) -> Self {
        Self {
            data,
            pos: start,
            end,
        }
    }
    fn align(&mut self, boundary: usize) -> CuaResult<()> {
        let rem = self.pos % boundary;
        if rem != 0 {
            let pad = boundary - rem;
            if self.pos + pad > self.end {
                return Err(CuaError::new("DBUS", "Truncated alignment padding"));
            }
            self.pos += pad;
        }
        Ok(())
    }
    fn take(&mut self, n: usize) -> CuaResult<&'a [u8]> {
        if self.pos + n > self.end {
            return Err(CuaError::new("DBUS", "Truncated D-Bus value"));
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }
    fn u8(&mut self) -> CuaResult<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> CuaResult<u16> {
        self.align(2)?;
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> CuaResult<i16> {
        self.align(2)?;
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> CuaResult<u32> {
        self.align(4)?;
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> CuaResult<i32> {
        self.align(4)?;
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> CuaResult<u64> {
        self.align(8)?;
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> CuaResult<i64> {
        self.align(8)?;
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> CuaResult<f64> {
        self.align(8)?;
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> CuaResult<String> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        let nul = self.u8()?;
        if nul != 0 {
            return Err(CuaError::new("DBUS", "D-Bus string missing NUL terminator"));
        }
        String::from_utf8(bytes.to_vec())
            .map_err(|_| CuaError::new("DBUS", "D-Bus string is not UTF-8"))
    }
    fn signature(&mut self) -> CuaResult<String> {
        let len = self.u8()? as usize;
        let bytes = self.take(len)?;
        let nul = self.u8()?;
        if nul != 0 {
            return Err(CuaError::new(
                "DBUS",
                "D-Bus signature missing NUL terminator",
            ));
        }
        String::from_utf8(bytes.to_vec())
            .map_err(|_| CuaError::new("DBUS", "D-Bus signature is not UTF-8"))
    }
}

/// Unmarshal one value of `signature` from `data` starting at `offset`.
pub fn unmarshal_at(signature: &str, data: &[u8], offset: usize) -> CuaResult<(DbusValue, usize)> {
    let signature = single_type(signature)?;
    let mut reader = Reader::new(data, offset, data.len());
    let value = read_value(&mut reader, signature)?;
    Ok((value, reader.pos))
}

pub fn unmarshal_body(signature: &str, data: &[u8]) -> CuaResult<Vec<DbusValue>> {
    let mut values = Vec::new();
    let mut reader = Reader::new(data, 0, data.len());
    let mut rest = signature;
    while !rest.is_empty() {
        let end = type_end(rest, 0)?;
        let ty = &rest[..end];
        values.push(read_value(&mut reader, ty)?);
        rest = &rest[end..];
    }
    Ok(values)
}

fn read_value(reader: &mut Reader<'_>, ty: &str) -> CuaResult<DbusValue> {
    let bytes = ty.as_bytes();
    match bytes[0] {
        b'y' => Ok(DbusValue::Byte(reader.u8()?)),
        b'b' => Ok(DbusValue::Bool(reader.u32()? != 0)),
        b'n' => Ok(DbusValue::Int16(reader.i16()?)),
        b'q' => Ok(DbusValue::Uint16(reader.u16()?)),
        b'i' => Ok(DbusValue::Int32(reader.i32()?)),
        b'u' => Ok(DbusValue::Uint32(reader.u32()?)),
        b'h' => Ok(DbusValue::UnixFd(reader.u32()?)),
        b'x' => Ok(DbusValue::Int64(reader.i64()?)),
        b't' => Ok(DbusValue::Uint64(reader.u64()?)),
        b'd' => Ok(DbusValue::Double(reader.f64()?)),
        b's' => Ok(DbusValue::String(reader.string()?)),
        b'o' => Ok(DbusValue::ObjectPath(reader.string()?)),
        b'g' => Ok(DbusValue::Signature(reader.signature()?)),
        b'v' => {
            let sig = reader.signature()?;
            let inner_ty = single_type(&sig)?;
            reader.align(alignment(inner_ty))?;
            let inner = read_value(reader, inner_ty)?;
            Ok(DbusValue::Variant(Box::new(inner)))
        }
        b'a' => {
            let elem_ty = &ty[1..];
            let len = reader.u32()? as usize;
            reader.align(alignment(elem_ty))?;
            let start = reader.pos;
            let end = start
                .checked_add(len)
                .ok_or_else(|| CuaError::new("DBUS", "Array length overflow"))?;
            if end > reader.end {
                return Err(CuaError::new("DBUS", "Truncated D-Bus array"));
            }
            let mut sub = Reader::new(reader.data, start, end);
            let mut values = Vec::new();
            while sub.pos < end {
                values.push(read_value(&mut sub, elem_ty)?);
            }
            reader.pos = end;
            Ok(DbusValue::Array(values))
        }
        b'(' => {
            reader.align(8)?;
            let mut values = Vec::new();
            let mut rest = &ty[1..ty.len() - 1];
            while !rest.is_empty() {
                let end = type_end(rest, 0)?;
                values.push(read_value(reader, &rest[..end])?);
                rest = &rest[end..];
            }
            Ok(DbusValue::Struct(values))
        }
        b'{' => {
            reader.align(8)?;
            let mut values = Vec::new();
            let mut rest = &ty[1..ty.len() - 1];
            while !rest.is_empty() {
                let end = type_end(rest, 0)?;
                values.push(read_value(reader, &rest[..end])?);
                rest = &rest[end..];
            }
            if values.len() != 2 {
                return Err(CuaError::new("DBUS", "Invalid D-Bus dict entry"));
            }
            let value = values.pop().unwrap();
            let key = values.pop().unwrap();
            Ok(DbusValue::DictEntry(Box::new((key, value))))
        }
        other => Err(CuaError::new(
            "DBUS",
            format!("Unsupported D-Bus type {:?}", other as char),
        )),
    }
}

#[derive(Debug, Clone, Default)]
pub struct HeaderFields {
    pub fields: BTreeMap<u8, DbusValue>,
    pub signature: String,
    pub reply_serial: Option<u32>,
}

impl HeaderFields {
    pub fn path(&self) -> Option<&str> {
        self.fields
            .get(&1)
            .and_then(|v| v.unwrap_variant().as_str())
    }
    pub fn interface(&self) -> Option<&str> {
        self.fields
            .get(&2)
            .and_then(|v| v.unwrap_variant().as_str())
    }
    pub fn member(&self) -> Option<&str> {
        self.fields
            .get(&3)
            .and_then(|v| v.unwrap_variant().as_str())
    }
    pub fn error_name(&self) -> Option<&str> {
        self.fields
            .get(&4)
            .and_then(|v| v.unwrap_variant().as_str())
    }
    pub fn sender(&self) -> Option<&str> {
        self.fields
            .get(&7)
            .and_then(|v| v.unwrap_variant().as_str())
    }
    pub fn unix_fds(&self) -> usize {
        self.fields
            .get(&9)
            .and_then(|v| v.unwrap_variant().as_u32())
            .unwrap_or(0) as usize
    }
}

pub fn encode_header_fields(fields: &[(u8, &str, DbusValue)]) -> Vec<u8> {
    // The header-fields array starts at message offset 12; its 4-byte length
    // already lands the data at offset 16 (8-aligned), so the entries must be
    // aligned relative to their own start rather than having Writer add
    // another padding gap after the length.
    let mut entries = Writer::new();
    for (code, signature, value) in fields {
        entries.write_struct(|w| {
            w.write_byte(*code);
            w.write_variant(signature, |w| match value {
                DbusValue::ObjectPath(v) | DbusValue::String(v) => w.write_string(v),
                DbusValue::Signature(v) => w.write_signature(v),
                DbusValue::Uint32(v) | DbusValue::UnixFd(v) => w.write_u32(*v),
                _ => w.write_u32(0),
            });
        });
    }
    let mut out = Vec::with_capacity(4 + entries.buf.len());
    out.extend_from_slice(&(entries.buf.len() as u32).to_le_bytes());
    out.extend_from_slice(&entries.buf);
    out
}

/// Encode a METHOD_CALL message.
pub fn encode_method_call(
    serial: u32,
    destination: &str,
    path: &str,
    interface: &str,
    member: &str,
    signature: &str,
    body: &[u8],
) -> Vec<u8> {
    encode_method_call_with_fds(
        serial,
        destination,
        path,
        interface,
        member,
        signature,
        body,
        0,
    )
}

/// Encode a METHOD_CALL message carrying `n_fds` Unix file descriptors. The
/// body's `h` values are indices into the descriptor list sent alongside it.
pub fn encode_method_call_with_fds(
    serial: u32,
    destination: &str,
    path: &str,
    interface: &str,
    member: &str,
    signature: &str,
    body: &[u8],
    n_fds: usize,
) -> Vec<u8> {
    let mut header_fields: Vec<(u8, &str, DbusValue)> = vec![
        (1, "o", DbusValue::ObjectPath(path.to_string())),
        (2, "s", DbusValue::String(interface.to_string())),
        (3, "s", DbusValue::String(member.to_string())),
        (6, "s", DbusValue::String(destination.to_string())),
        (8, "g", DbusValue::Signature(signature.to_string())),
    ];
    if n_fds > 0 {
        header_fields.push((9, "u", DbusValue::Uint32(n_fds as u32)));
    }
    let fields = encode_header_fields(&header_fields);
    let mut message = Vec::with_capacity(16 + fields.len() + body.len() + 8);
    message.extend_from_slice(&[b'l', 1, 0, 1]);
    message.extend_from_slice(&(body.len() as u32).to_le_bytes());
    message.extend_from_slice(&serial.to_le_bytes());
    message.extend_from_slice(&fields);
    while message.len() % 8 != 0 {
        message.push(0);
    }
    message.extend_from_slice(body);
    message
}

pub(crate) fn parse_header_fields(data: &[u8], offset: usize) -> CuaResult<(HeaderFields, usize)> {
    let mut reader = Reader::new(data, offset, data.len());
    let len = reader.u32()? as usize;
    reader.align(8)?;
    let start = reader.pos;
    let end = start
        .checked_add(len)
        .ok_or_else(|| CuaError::new("DBUS", "Header length overflow"))?;
    if end > data.len() {
        return Err(CuaError::new("DBUS", "Truncated D-Bus header"));
    }
    let mut fields_reader = Reader::new(data, start, end);
    let mut map = BTreeMap::new();
    let mut signature = String::new();
    let mut reply_serial = None;
    while fields_reader.pos < end {
        fields_reader.align(8)?;
        if fields_reader.pos >= end {
            break;
        }
        let code = fields_reader.u8()?;
        let variant_sig = fields_reader.signature()?;
        let inner_ty = single_type(&variant_sig)?;
        fields_reader.align(alignment(inner_ty))?;
        let value = read_value(&mut fields_reader, inner_ty)?;
        if code == 8 {
            if let DbusValue::Signature(sig) = &value {
                signature = sig.clone();
            }
        } else if code == 5 {
            if let Some(v) = value.as_u32() {
                reply_serial = Some(v);
            }
        }
        map.insert(code, DbusValue::Variant(Box::new(value)));
    }
    let mut end_pos = end;
    // Align to the body boundary (8).
    while end_pos % 8 != 0 {
        end_pos += 1;
    }
    Ok((
        HeaderFields {
            fields: map,
            signature,
            reply_serial,
        },
        end_pos,
    ))
}

/// A synchronous D-Bus connection with Unix-fd support for the desktop portal.
pub struct DbusConnection {
    reader: UnixStream,
    writer: UnixStream,
    serial: u32,
    timeout: Duration,
    signals: VecDeque<QueuedSignal>,
}

#[derive(Debug, Clone)]
struct QueuedSignal {
    path: String,
    interface: String,
    member: String,
    values: Vec<DbusValue>,
}

/// Encode a METHOD_RETURN reply (also used by test doubles and tooling).
pub fn encode_method_return(
    serial: u32,
    reply_serial: u32,
    signature: &str,
    body: &[u8],
) -> Vec<u8> {
    encode_method_return_with_fds(serial, reply_serial, signature, body, 0)
}

/// Encode a METHOD_RETURN carrying `n_fds` descriptors alongside the body.
pub fn encode_method_return_with_fds(
    serial: u32,
    reply_serial: u32,
    signature: &str,
    body: &[u8],
    n_fds: usize,
) -> Vec<u8> {
    let mut header_fields = vec![
        (5, "u", DbusValue::Uint32(reply_serial)),
        (8, "g", DbusValue::Signature(signature.to_string())),
    ];
    if n_fds > 0 {
        header_fields.push((9, "u", DbusValue::Uint32(n_fds as u32)));
    }
    let fields = encode_header_fields(&header_fields);
    encode_message(2, serial, body, fields)
}

/// Encode a SIGNAL message (also used by test doubles and tooling).
#[allow(clippy::too_many_arguments)]
pub fn encode_signal(
    serial: u32,
    path: &str,
    interface: &str,
    member: &str,
    signature: &str,
    body: &[u8],
) -> Vec<u8> {
    let fields = encode_header_fields(&[
        (1, "o", DbusValue::ObjectPath(path.to_string())),
        (2, "s", DbusValue::String(interface.to_string())),
        (3, "s", DbusValue::String(member.to_string())),
        (8, "g", DbusValue::Signature(signature.to_string())),
    ]);
    encode_message(4, serial, body, fields)
}

fn encode_message(msg_type: u8, serial: u32, body: &[u8], fields: Vec<u8>) -> Vec<u8> {
    let mut message = Vec::with_capacity(16 + fields.len() + body.len() + 8);
    message.extend_from_slice(&[b'l', msg_type, 0, 1]);
    message.extend_from_slice(&(body.len() as u32).to_le_bytes());
    message.extend_from_slice(&serial.to_le_bytes());
    message.extend_from_slice(&fields);
    while message.len() % 8 != 0 {
        message.push(0);
    }
    message.extend_from_slice(body);
    message
}

#[derive(Debug)]
struct DecodedMessage {
    msg_type: u8,
    #[allow(dead_code)]
    serial: u32,
    fields: HeaderFields,
    body: Vec<u8>,
    fds: Vec<ReceivedFd>,
}

const DEFAULT_DBUS_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_QUEUED_SIGNALS: usize = 64;

impl DbusConnection {
    pub fn connect(address: &str) -> CuaResult<Self> {
        let path = parse_unix_path(address).ok_or_else(|| {
            CuaError::new(
                "DBUS",
                format!("Unsupported D-Bus address {address:?} (expected unix:path=...)"),
            )
        })?;
        let stream = UnixStream::connect(&path).map_err(|error| {
            CuaError::new(
                "DBUS",
                format!("Cannot connect to D-Bus at {path}: {error}"),
            )
        })?;
        let _ = stream.set_read_timeout(Some(DEFAULT_DBUS_TIMEOUT));
        let _ = stream.set_write_timeout(Some(DEFAULT_DBUS_TIMEOUT));
        let writer = stream.try_clone().map_err(|error| {
            CuaError::new("DBUS", format!("Cannot clone D-Bus socket: {error}"))
        })?;
        let mut reader = stream;
        authenticate(&mut reader, &writer)?;
        Ok(Self {
            reader,
            writer,
            serial: 1,
            timeout: DEFAULT_DBUS_TIMEOUT,
            signals: VecDeque::new(),
        })
    }

    /// Open the session bus from the environment or the standard per-user path.
    pub fn connect_session() -> CuaResult<Self> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                let uid = current_uid().unwrap_or(1000);
                format!("unix:path=/run/user/{uid}/bus")
            });
        Self::connect(&address)
    }

    /// Set the read timeout used by ordinary calls and signal waits.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
        let _ = self.reader.set_read_timeout(Some(timeout));
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn call(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        body: &[u8],
    ) -> CuaResult<(Vec<DbusValue>, HeaderFields)> {
        let (values, fields, fds) = self.call_with_fds(
            destination,
            path,
            interface,
            member,
            signature,
            body,
            &[],
        )?;
        drop(fds);
        Ok((values, fields))
    }

    /// Send a method call carrying `fds` with SCM_RIGHTS and return the reply
    /// values plus any file descriptors that arrived on the reply.
    #[allow(clippy::too_many_arguments)]
    pub fn call_with_fds(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        body: &[u8],
        fds: &[RawFd],
    ) -> CuaResult<(Vec<DbusValue>, HeaderFields, Vec<ReceivedFd>)> {
        let serial = self.serial;
        self.serial = self.serial.wrapping_add(1).max(1);
        let message = encode_method_call_with_fds(
            serial,
            destination,
            path,
            interface,
            member,
            signature,
            body,
            fds.len(),
        );
        send_message(self.writer.as_raw_fd(), &message, fds)?;
        loop {
            let parsed = self.read_message()?;
            match parsed.msg_type {
                2 => {
                    if parsed.fields.reply_serial == Some(serial) {
                        let values =
                            unmarshal_body(&parsed.fields.signature, &parsed.body).map_err(
                                |error| {
                                    CuaError::new(
                                        "DBUS",
                                        format!(
                                            "Malformed D-Bus reply to {interface}.{member}: {}",
                                            error.message
                                        ),
                                    )
                                },
                            )?;
                        return Ok((values, parsed.fields, parsed.fds));
                    }
                    drop(parsed.fds);
                }
                3 => {
                    if parsed.fields.reply_serial == Some(serial) {
                        let values = unmarshal_body(&parsed.fields.signature, &parsed.body)
                            .unwrap_or_default();
                        let detail = values
                            .first()
                            .and_then(DbusValue::as_str)
                            .unwrap_or("D-Bus error");
                        let code = parsed
                            .fields
                            .error_name()
                            .unwrap_or("org.freedesktop.DBus.Error.Failed");
                        return Err(CuaError::new(
                            code.rsplit('.').next().unwrap_or("DBUS"),
                            format!("{code}: {detail}"),
                        ));
                    }
                    drop(parsed.fds);
                }
                4 => {
                    self.queue_signal(parsed)?;
                }
                _ => {
                    drop(parsed.fds);
                }
            }
        }
    }

    /// Register a D-Bus signal match rule on the session bus.
    pub fn add_match(&mut self, rule: &str) -> CuaResult<()> {
        let mut writer = Writer::new();
        writer.write_string(rule);
        self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            "s",
            &writer.buf,
        )?;
        Ok(())
    }

    /// Wait for a signal matching `(path, interface, member)` until `timeout`.
    /// The connection's normal timeout is restored before returning.
    pub fn wait_signal(
        &mut self,
        path: &str,
        interface: &str,
        member: &str,
        timeout: Duration,
    ) -> CuaResult<Vec<DbusValue>> {
        if let Some(position) = self.signals.iter().position(|signal| {
            signal.path == path && signal.interface == interface && signal.member == member
        }) {
            let signal = self.signals.remove(position).unwrap();
            return Ok(signal.values);
        }
        let deadline = Instant::now() + timeout;
        let saved_timeout = self.timeout;
        let _ = self.reader.set_read_timeout(Some(timeout));
        let result = (|| -> CuaResult<Vec<DbusValue>> {
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(CuaError::new(
                        "PORTAL_TIMEOUT",
                        format!("Timed out waiting for {interface}.{member} on {path}"),
                    ));
                }
                let _ = self.reader.set_read_timeout(Some(remaining));
                self.timeout = remaining;
                let parsed = match self.read_message() {
                    Ok(parsed) => parsed,
                    Err(error)
                        if error.message.to_ascii_lowercase().contains("timed out")
                            || error.message.to_ascii_lowercase().contains("would block") =>
                    {
                        return Err(CuaError::new(
                            "PORTAL_TIMEOUT",
                            format!("Timed out waiting for {interface}.{member} on {path}"),
                        ));
                    }
                    Err(error) => return Err(error),
                };
                if parsed.msg_type == 4
                    && parsed.fields.path() == Some(path)
                    && parsed.fields.interface() == Some(interface)
                    && parsed.fields.member() == Some(member)
                {
                    let values = unmarshal_body(&parsed.fields.signature, &parsed.body)
                        .unwrap_or_default();
                    drop(parsed.fds);
                    return Ok(values);
                }
                if parsed.msg_type == 4 {
                    self.queue_signal(parsed)?;
                } else {
                    drop(parsed.fds);
                }
            }
        })();
        self.timeout = saved_timeout;
        let _ = self.reader.set_read_timeout(Some(saved_timeout));
        result
    }

    /// Remove and return the first queued signal matching the given
    /// interface/member (and optional path).
    pub fn take_signal(
        &mut self,
        interface: &str,
        member: &str,
        path: Option<&str>,
    ) -> Option<Vec<DbusValue>> {
        let position = self.signals.iter().position(|signal| {
            signal.interface == interface
                && signal.member == member
                && path.map(|expected| signal.path == expected).unwrap_or(true)
        })?;
        self.signals.remove(position).map(|signal| signal.values)
    }

    fn queue_signal(&mut self, parsed: DecodedMessage) -> CuaResult<()> {
        let interface = parsed.fields.interface().unwrap_or("").to_string();
        let member = parsed.fields.member().unwrap_or("").to_string();
        let path = parsed.fields.path().unwrap_or("").to_string();
        let values = unmarshal_body(&parsed.fields.signature, &parsed.body).unwrap_or_default();
        drop(parsed.fds);
        if self.signals.len() >= MAX_QUEUED_SIGNALS {
            self.signals.pop_front();
        }
        self.signals.push_back(QueuedSignal {
            path,
            interface,
            member,
            values,
        });
        Ok(())
    }

    fn read_message(&mut self) -> CuaResult<DecodedMessage> {
        let mut fds: Vec<ReceivedFd> = Vec::new();
        let mut fixed = [0u8; 12];
        read_exact_fds(
            self.reader.as_raw_fd(),
            &mut fixed,
            &mut fds,
            self.timeout,
            "header",
        )?;
        if fixed[0] != b'l' {
            return Err(CuaError::new(
                "DBUS",
                "Only little-endian D-Bus is supported",
            ));
        }
        let msg_type = fixed[1];
        let body_len = u32::from_le_bytes(fixed[4..8].try_into().unwrap()) as usize;
        let serial = u32::from_le_bytes(fixed[8..12].try_into().unwrap());
        let mut len_bytes = [0u8; 4];
        read_exact_fds(
            self.reader.as_raw_fd(),
            &mut len_bytes,
            &mut fds,
            self.timeout,
            "header length",
        )?;
        let fields_len = u32::from_le_bytes(len_bytes) as usize;
        let raw_end = 16usize.saturating_add(fields_len);
        let header_end = (raw_end + 7) & !7;
        let rest_len = header_end.saturating_sub(16);
        let mut rest = vec![0u8; rest_len];
        read_exact_fds(
            self.reader.as_raw_fd(),
            &mut rest,
            &mut fds,
            self.timeout,
            "header fields",
        )?;
        let mut header = Vec::with_capacity(16 + rest_len);
        header.extend_from_slice(&fixed);
        header.extend_from_slice(&len_bytes);
        header.extend_from_slice(&rest);
        let (fields, _) = parse_header_fields(&header, 12)?;
        let mut body = vec![0u8; body_len];
        if body_len > 0 {
            read_exact_fds(
                self.reader.as_raw_fd(),
                &mut body,
                &mut fds,
                self.timeout,
                "body",
            )?;
        }
        Ok(DecodedMessage {
            msg_type,
            serial,
            fields,
            body,
            fds,
        })
    }
}

fn send_message(fd: RawFd, message: &[u8], fds: &[RawFd]) -> CuaResult<()> {
    let mut offset = 0usize;
    let mut first = true;
    while offset < message.len() {
        let iov = [IoSlice::new(&message[offset..])];
        let cmsgs = if first && !fds.is_empty() {
            vec![ControlMessage::ScmRights(fds)]
        } else {
            Vec::new()
        };
        let sent = sendmsg::<()>(fd, &iov, &cmsgs, MsgFlags::MSG_NOSIGNAL, None).map_err(
            |error| CuaError::new("DBUS", format!("Writing D-Bus call failed: {error}")),
        )?;
        if sent == 0 {
            return Err(CuaError::new("DBUS", "D-Bus socket accepted no bytes"));
        }
        offset += sent;
        first = false;
    }
    Ok(())
}

fn read_exact_fds(
    fd: RawFd,
    buffer: &mut [u8],
    fds: &mut Vec<ReceivedFd>,
    timeout: Duration,
    what: &str,
) -> CuaResult<()> {
    let mut offset = 0usize;
    let deadline = Instant::now() + timeout.max(Duration::from_millis(1));
    let mut cmsg_space = nix::cmsg_space!([RawFd; 16]);
    while offset < buffer.len() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CuaError::new(
                "DBUS",
                format!("Reading D-Bus {what} timed out"),
            ));
        }
        let mut iov = [IoSliceMut::new(&mut buffer[offset..])];
        let flags = MsgFlags::MSG_CMSG_CLOEXEC;
        let received = match recvmsg::<()>(fd, &mut iov, Some(&mut cmsg_space), flags) {
            Ok(received) => received,
            Err(nix::errno::Errno::EAGAIN) => {
                return Err(CuaError::new(
                    "DBUS",
                    format!("Reading D-Bus {what} timed out"),
                ));
            }
            Err(error) => {
                return Err(CuaError::new(
                    "DBUS",
                    format!("Reading D-Bus {what} failed: {error}"),
                ));
            }
        };
        for cmsg in received.cmsgs() {
            if let ControlMessageOwned::ScmRights(rights) = cmsg {
                for raw in rights {
                    fds.push(ReceivedFd::new(raw));
                }
            }
        }
        let count = received.bytes;
        if count == 0 {
            return Err(CuaError::new(
                "DBUS",
                format!("D-Bus closed while reading {what}"),
            ));
        }
        offset += count;
    }
    Ok(())
}

fn read_line(stream: &mut UnixStream) -> CuaResult<String> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        stream
            .read_exact(&mut byte)
            .map_err(|error| CuaError::new("DBUS", format!("D-Bus auth failed: {error}")))?;
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
        if line.len() > 4096 {
            return Err(CuaError::new("DBUS", "D-Bus auth line is too long"));
        }
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

fn authenticate(reader: &mut UnixStream, writer: &UnixStream) -> CuaResult<()> {
    let uid = current_uid().unwrap_or(1000);
    let uid_hex = hex::encode(uid.to_string());
    let mut writer = writer
        .try_clone()
        .map_err(|error| CuaError::new("DBUS", format!("Cannot write D-Bus auth: {error}")))?;
    writer
        .write_all(format!("\0AUTH EXTERNAL {uid_hex}\r\n").as_bytes())
        .map_err(|error| CuaError::new("DBUS", format!("D-Bus auth write failed: {error}")))?;
    writer
        .flush()
        .map_err(|error| CuaError::new("DBUS", format!("D-Bus auth flush failed: {error}")))?;
    let mut line = read_line(reader)?;
    if !line.starts_with("OK ") {
        let _ = writer.write_all(b"\0AUTH ANONYMOUS\r\n");
        let _ = writer.flush();
        line = read_line(reader)?;
        if !line.starts_with("OK ") {
            return Err(CuaError::new(
                "DBUS",
                format!("D-Bus authentication rejected: {}", line.trim()),
            ));
        }
    }
    writer
        .write_all(b"BEGIN\r\n")
        .map_err(|error| CuaError::new("DBUS", format!("D-Bus BEGIN failed: {error}")))?;
    writer
        .flush()
        .map_err(|error| CuaError::new("DBUS", format!("D-Bus BEGIN flush failed: {error}")))?;
    Ok(())
}

fn parse_unix_path(address: &str) -> Option<String> {
    for part in address.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("unix:") {
            for kv in rest.split(',') {
                if let Some(path) = kv.strip_prefix("path=") {
                    if !path.is_empty() {
                        return Some(path.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn current_uid() -> Option<u32> {
    if let Ok(uid) = std::env::var("UID") {
        if let Ok(value) = uid.trim().parse::<u32>() {
            return Some(value);
        }
    }
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse::<u32>().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marshal_roundtrip_basic_and_containers() {
        let mut w = Writer::new();
        w.write_string("hello");
        w.write_u32(42);
        w.write_array("(so)", |w| {
            w.write_struct(|w| {
                w.write_string(":1.5");
                w.write_string("/org/a11y/atspi/accessible/root");
            });
        });
        w.write_variant("i", |w| w.write_i32(-7));
        let values = unmarshal_body("su a(so) v".replace(' ', "").as_str(), &w.buf).unwrap();
        assert_eq!(values.len(), 4);
        assert_eq!(values[0].as_str(), Some("hello"));
        assert_eq!(values[1].as_u32(), Some(42));
        let array = values[2].as_array().unwrap();
        assert_eq!(array.len(), 1);
        let tuple = array[0].as_struct().unwrap();
        assert_eq!(tuple[0].as_str(), Some(":1.5"));
        assert_eq!(tuple[1].as_str(), Some("/org/a11y/atspi/accessible/root"));
        assert_eq!(values[3].unwrap_variant().as_i32(), Some(-7));
    }

    #[test]
    fn header_fields_begin_at_offset_sixteen() {
        let message = encode_method_call(
            7,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            "s",
            b"",
        );
        let fields_len = u32::from_le_bytes(message[12..16].try_into().unwrap()) as usize;
        assert!(fields_len > 0);
        let (fields, end) = parse_header_fields(&message, 12).unwrap();
        assert_eq!(fields.interface(), Some("org.freedesktop.DBus"));
        assert_eq!(fields.member(), Some("AddMatch"));
        assert_eq!(end, message.len());
    }

    #[test]
    fn method_call_encodes_expected_header_fields() {
        let message = encode_method_call(
            7,
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.a11y.Bus",
            "GetAddress",
            "",
            &[],
        );
        assert_eq!(message[0], b'l');
        assert_eq!(message[1], 1);
        assert_eq!(u32::from_le_bytes(message[4..8].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(message[8..12].try_into().unwrap()), 7);
    }
}
