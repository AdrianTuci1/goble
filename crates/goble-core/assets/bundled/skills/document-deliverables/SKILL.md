---
name: document-deliverables
description: "Create, edit and verify office deliverables: Excel workbooks (xlsx), Word documents (docx), PowerPoint decks (pptx) and PDFs. Use when the user asks for a downloadable document, spreadsheet or slide deck, or wants an existing one revised."
metadata:
  icon: file-markdown
  summary: "Create and verify xlsx, docx, pptx and PDF deliverables."
---

# Document Deliverables

Deliver a real file, not a description of one. Work in the workspace, keep the
source (Markdown or data) beside the generated file, and verify the artifact
before you link it.

## Pick the format

| Request | Format | Default tool |
| --- | --- | --- |
| Data, formulas, multiple sheets | `.xlsx` | `openpyxl` |
| Report, memo, proposal, contract | `.docx` | `python-docx` |
| Slides, deck, presentation | `.pptx` | `python-pptx` |
| Shareable read-only export | `.pdf` | LibreOffice headless or a PDF library |
| Diagram inside a document | PNG/SVG | a drawing library, embedded at final size |

If the user asks for a PDF only, build the DOCX or PPTX source first when the
content is likely to be revised, then export the PDF.

## Process

1. **Collect the source material.** Confirm the audience, language, units,
   currency and deadline from the prompt or files. Do not invent figures.
2. **Outline before building.** For a report: title, summary, sections,
   appendix. For a deck: one message per slide, speaker notes for detail. For a
   workbook: one sheet per question, a README sheet for definitions.
3. **Create the file with a script.** Generate the deliverable from a
   reproducible script, not by hand-editing the binary. Keep the script in the
   workspace so the user can re-run it.
4. **Verify the artifact.** Open the produced file with the same library,
   enumerate sheets/slides/sections, assert expected counts and text, and render
   it to images or PDF when a visual check matters.
5. **Deliver.** Give the absolute path, a one-line description, and what was
   verified. State any check that could not be performed.

## Format rules

### xlsx

- Use a header row with frozen panes, explicit column widths and one number
  format per column.
- Put raw data on its own sheet; keep formulas on the summary sheet.
- Use `=SUM()`/`=AVERAGE()` over explicit ranges; never hardcode a total that
  the sheet can compute.
- Recalculate in LibreOffice or Excel after writing formulas, then read the
  cached values back to verify.
- Avoid merged cells for data. Merge only presentation cells.

### docx

- Use the built-in Heading 1/2/3 styles, not manually bolded paragraphs.
- Set page size, margins, language and a single body font at the document
  level.
- Use real tables with a header row; repeat the header across pages.
- Put page numbers in the footer and the title in the document properties.
- For a long report, add a table of contents field and a page break before
  major sections.

### pptx

- Set the slide size to 16:9 unless the user asks otherwise.
- One idea per slide, a short title, at most six bullets, and a visual on every
  content slide where possible.
- Use a consistent accent colour and a single font family; minimum body size
  16 pt.
- Put the detail in speaker notes rather than shrinking text.
- Export to PDF and inspect every slide for overflow before delivering.

### PDF

- Generate from the source document so text stays selectable.
- Embed fonts, set document metadata, and verify the page count.
- For a signed or scanned source, do not rewrite the content; annotate it in a
  separate layer.

## Verification checklist

- The file opens without repair warnings in its native application.
- The expected number of sheets, sections or slides is present.
- Every required string is found and no placeholder remains (`TODO`,
  `Lorem ipsum`, `TBD`).
- Numbers reconcile with the source; formulas have cached values.
- Images are embedded, not linked, and are at least 150 dpi at final size.
- The rendered pages/slides show no clipping, overlap or missing glyphs.
- The file is saved in the workspace and the path in the reply resolves.

## Failure handling

If a library is missing, install it in a virtual environment or use the
application's own export path. Do not substitute a fake `.docx`/`.xlsx` (a text
file with the extension) or a screenshot of a document. If a renderer is
unavailable, complete structural verification and say plainly that visual
verification was not performed.
