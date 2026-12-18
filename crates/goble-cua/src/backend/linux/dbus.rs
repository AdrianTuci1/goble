//! Minimal pure-Rust D-Bus client (little-endian, unix socket) used for AT-SPI
//! and xdg-desktop-portal probes. No unsafe code and no system libdbus.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::error::{CuaError, CuaResult};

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
}

pub fn encode_header_fields(fields: &[(u8, &str, DbusValue)]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.write_array("(yv)", |w| {
        for (code, signature, value) in fields {
            w.write_struct(|w| {
                w.write_byte(*code);
                w.write_variant(signature, |w| match value {
                    DbusValue::ObjectPath(v) | DbusValue::String(v) => w.write_string(v),
                    DbusValue::Signature(v) => w.write_signature(v),
                    DbusValue::Uint32(v) | DbusValue::UnixFd(v) => w.write_u32(*v),
                    _ => w.write_u32(0),
                });
            });
        }
    });
    writer.buf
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
    let fields = encode_header_fields(&[
        (1, "o", DbusValue::ObjectPath(path.to_string())),
        (2, "s", DbusValue::String(interface.to_string())),
        (3, "s", DbusValue::String(member.to_string())),
        (6, "s", DbusValue::String(destination.to_string())),
        (8, "g", DbusValue::Signature(signature.to_string())),
    ]);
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

struct ParsedMessage {
    msg_type: u8,
    serial: u32,
    fields: HeaderFields,
    body: Vec<u8>,
}

fn parse_header_fields(data: &[u8], offset: usize) -> CuaResult<(HeaderFields, usize)> {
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

/// A synchronous D-Bus connection.
pub struct DbusConnection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    serial: u32,
}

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
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
        let writer = stream.try_clone().map_err(|error| {
            CuaError::new("DBUS", format!("Cannot clone D-Bus socket: {error}"))
        })?;
        let mut reader = BufReader::new(stream);
        authenticate(&mut reader, &writer)?;
        Ok(Self {
            reader,
            writer,
            serial: 1,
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

    pub fn call(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        body: &[u8],
    ) -> CuaResult<(Vec<DbusValue>, HeaderFields)> {
        let serial = self.serial;
        self.serial = self.serial.wrapping_add(1).max(1);
        let message = encode_method_call(
            serial,
            destination,
            path,
            interface,
            member,
            signature,
            body,
        );
        self.writer.write_all(&message).map_err(|error| {
            CuaError::new("DBUS", format!("Writing D-Bus call failed: {error}"))
        })?;
        self.writer.flush().map_err(|error| {
            CuaError::new("DBUS", format!("Flushing D-Bus call failed: {error}"))
        })?;
        loop {
            let parsed = self.read_message()?;
            match parsed.msg_type {
                2 => {
                    if parsed.fields.reply_serial == Some(serial) {
                        let values = unmarshal_body(&parsed.fields.signature, &parsed.body)?;
                        return Ok((values, parsed.fields));
                    }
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
                }
                _ => {
                    // Signals or replies for another request: keep reading.
                    let _ = parsed.serial;
                }
            }
        }
    }

    fn read_message(&mut self) -> CuaResult<ParsedMessage> {
        let mut fixed = [0u8; 12];
        self.reader.read_exact(&mut fixed).map_err(|error| {
            CuaError::new("DBUS", format!("Reading D-Bus header failed: {error}"))
        })?;
        if fixed[0] != b'l' {
            return Err(CuaError::new(
                "DBUS",
                "Only little-endian D-Bus is supported",
            ));
        }
        let msg_type = fixed[1];
        let body_len = u32::from_le_bytes(fixed[4..8].try_into().unwrap()) as usize;
        let serial = u32::from_le_bytes(fixed[8..12].try_into().unwrap());
        // Read the rest of the header: at least the array length, then peek length.
        let mut len_bytes = [0u8; 4];
        self.reader.read_exact(&mut len_bytes).map_err(|error| {
            CuaError::new(
                "DBUS",
                format!("Reading D-Bus header length failed: {error}"),
            )
        })?;
        let fields_len = u32::from_le_bytes(len_bytes) as usize;
        // Header fields array data starts at 16; read up to fields_len + 8 padding.
        // The total header ends at a multiple of 8 after start 12 + 4 + pad(4) = 16 + fields_len.
        let header_end = {
            let raw_end = 16 + fields_len;
            (raw_end + 7) & !7
        };
        let rest_len = header_end.saturating_sub(16);
        let mut rest = vec![0u8; rest_len];
        self.reader.read_exact(&mut rest).map_err(|error| {
            CuaError::new(
                "DBUS",
                format!("Reading D-Bus header fields failed: {error}"),
            )
        })?;
        let mut header = Vec::with_capacity(16 + rest_len);
        header.extend_from_slice(&fixed);
        header.extend_from_slice(&len_bytes);
        header.extend_from_slice(&rest);
        let (fields, _) = parse_header_fields(&header, 12)?;
        let mut body = vec![0u8; body_len];
        if body_len > 0 {
            self.reader.read_exact(&mut body).map_err(|error| {
                CuaError::new("DBUS", format!("Reading D-Bus body failed: {error}"))
            })?;
        }
        Ok(ParsedMessage {
            msg_type,
            serial,
            fields,
            body,
        })
    }
}

fn authenticate(reader: &mut BufReader<UnixStream>, writer: &UnixStream) -> CuaResult<()> {
    let uid = current_uid().unwrap_or(1000);
    let uid_hex = hex::encode(uid.to_string());
    let writer = writer;
    let mut writer = writer
        .try_clone()
        .map_err(|error| CuaError::new("DBUS", format!("Cannot write D-Bus auth: {error}")))?;
    let mut line = String::new();
    let _ = writer.write_all(format!("\0AUTH EXTERNAL {uid_hex}\r\n").as_bytes());
    let _ = writer.flush();
    reader
        .read_line(&mut line)
        .map_err(|error| CuaError::new("DBUS", format!("D-Bus auth failed: {error}")))?;
    if !line.starts_with("OK ") {
        // Fall back to anonymous auth for permissive test buses.
        line.clear();
        let _ = writer.write_all(b"\0AUTH ANONYMOUS\r\n");
        let _ = writer.flush();
        reader.read_line(&mut line).map_err(|error| {
            CuaError::new("DBUS", format!("D-Bus anonymous auth failed: {error}"))
        })?;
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
