---
name: generative-ui
description: "How to design and deliver rich visual content in Octomus: Markdown tables and Mermaid diagrams inline, self-contained HTML artifacts for interactive widgets, and a file in the Browser or file tab for full-page experiences. Use when plain prose is the wrong medium for the answer."
metadata:
  icon: sparkle
  summary: "Build rich HTML artifacts and inline widgets for chat."
---

# Generative UI in Octomus

Prefer the lightest medium that carries the idea. A table beats a card, a
Mermaid diagram beats a screenshot, and a small HTML artifact beats a wall of
text only when the user needs to interact with the data.

## Choose the medium

| Need | Use |
| --- | --- |
| Comparison, short list, status | Markdown table |
| Flow, sequence, architecture | Mermaid code fence |
| Chart or dashboard the user should inspect | Self-contained HTML artifact |
| Multi-step interactive tool | HTML artifact opened in the Browser tab |
| Reusable full-page view | HTML file in the workspace |

## Workflow

1. Decide the question the visual answers and the one number or comparison it
   must make obvious.
2. Write a self-contained HTML file in the workspace. No build step, no local
   server, no external JavaScript. Inline the CSS and data.
3. Keep the artifact usable at 360 px wide and at desktop width.
4. Render it once with a headless browser if one is available; otherwise open
   it in the Browser tab and check for overflow, contrast and clipped labels.
5. Link the file with an absolute path and say what it shows.

## HTML artifact rules

- **Self-contained**: one `.html` file, inline CSS and JavaScript, data embedded
  as JSON. Use a system font stack; do not depend on a CDN.
- **Theme-aware**: honour `prefers-color-scheme` and use CSS custom properties
  for surface, text, muted text, border and accent. Do not hardcode white text
  on a dark card or vice versa.
- **Responsive**: fluid widths, `min-width: 0` on flex/grid children,
  `overflow-x: auto` for wide tables, and a single-column layout below 640 px.
- **Accessible**: real buttons and labels, visible focus, at least 4.5:1
  contrast for body text, and no colour-only status.
- **Deterministic**: no remote fetches at render time. If the chart needs data,
  embed a small fixture or read a workspace JSON file through the file view.
- **No secrets**: an artifact is a file the user can share. Keep tokens, local
  paths and personal data out of it unless the user explicitly asks.

## Inline vs standalone

Use a compact inline block for one chart or one control row. Anything with
tabs, filters, search or a long list becomes a full-page artifact opened in the
Browser or file tab; do not nest scroll areas inside a chat bubble.

## Example skeleton

```html
<!doctype html>
<html>
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <style>
    :root { --bg:#fff; --fg:#1f1f1f; --muted:#6f6f6f; --line:#e0e0e0; --accent:#2563eb; }
    @media (prefers-color-scheme: dark) {
      :root { --bg:#161616; --fg:#e8e8e8; --muted:#9a9a9a; --line:#333; --accent:#60a5fa; }
    }
    body { margin:0; padding:16px; background:var(--bg); color:var(--fg); font:14px/1.5 system-ui, sans-serif; }
    .bar { display:flex; gap:12px; align-items:center; flex-wrap:wrap; }
    input[type=range] { accent-color:var(--accent); }
    canvas { width:100%; height:auto; }
  </style>
</head>
<body>
  <div class="bar"><label>Workers <input id="n" type="range" min="1" max="32" value="8"></label><strong id="out">8</strong></div>
  <canvas id="chart" width="640" height="240"></canvas>
  <script>
    const n = document.getElementById('n'), out = document.getElementById('out'), chart = document.getElementById('chart');
    function draw() {
      out.textContent = n.value;
      const ctx = chart.getContext('2d');
      const dark = matchMedia('(prefers-color-scheme: dark)').matches;
      ctx.clearRect(0, 0, chart.width, chart.height);
      ctx.fillStyle = dark ? '#60a5fa' : '#2563eb';
      for (let i = 0; i < 16; i++) ctx.fillRect(20 + i * 38, 220 - i * 10, 24, i * 10);
    }
    n.addEventListener('input', draw);
    matchMedia('(prefers-color-scheme: dark)').addEventListener('change', draw);
    draw();
  </script>
</body>
</html>
```

## Verification

- Open at 360 px and 1280 px; no horizontal page scroll, no clipped labels.
- Toggle light and dark; every text/surface pair stays readable.
- Keyboard through every control; focus is visible.
- The artifact's data matches the source; no fake "live" numbers.
