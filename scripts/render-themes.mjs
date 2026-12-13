import { execFileSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const binary = process.env.CHYRON_BINARY ?? join(root, "target/release/chyron");
const now = Number(process.env.CHYRON_NOW ?? 1765640000);
const sample = JSON.parse(readFileSync(join(root, "config/sample.json"), "utf8"));

const calm = {
  ...sample,
  session_name: "status line themes",
  model: { id: "claude-opus-5-5", display_name: "Opus 5.5" },
  effort: { level: "medium" },
  cost: {
    total_cost_usd: 27.45,
    total_duration_ms: 8286000,
    total_api_duration_ms: 2879000,
    total_lines_added: 2564,
    total_lines_removed: 220,
  },
  context_window: {
    total_input_tokens: 162247,
    total_output_tokens: 31000,
    context_window_size: 1000000,
    used_percentage: 41,
    remaining_percentage: 59,
    current_usage: {
      input_tokens: 6,
      output_tokens: 900,
      cache_creation_input_tokens: 1800,
      cache_read_input_tokens: 160441,
    },
  },
  rate_limits: {
    seven_day: { used_percentage: 7, resets_at: now + 6 * 86400 + 4 * 3600 },
  },
  prompt_cache: {
    warm: true,
    caching_observed: true,
    ttl: "1h",
    expires_at: now + 3580,
    requests: 163,
    misses: 0,
    hit_ratio: 0.986,
    cache_write_tokens: 487395,
    recache_tokens_if_cold: 160000,
    last_miss_cause: null,
  },
  vim: { mode: "INSERT" },
  pr: undefined,
};

const busy = {
  ...sample,
  session_name: "fix flaky gpu test",
  fast_mode: true,
  cost: {
    total_cost_usd: 14.2,
    total_duration_ms: 2843000,
    total_api_duration_ms: 1912000,
    total_lines_added: 412,
    total_lines_removed: 37,
  },
  context_window: {
    ...sample.context_window,
    total_input_tokens: 168000,
    used_percentage: 84,
    remaining_percentage: 16,
  },
  rate_limits: {
    five_hour: { used_percentage: 84, resets_at: now + 55 * 60 },
    seven_day: { used_percentage: 62, resets_at: now + 4 * 86400 + 23 * 3600 },
    spend_limit: {
      used_percentage: 62,
      resets_at: now + 9 * 86400 + 4 * 3600,
      used_usd: 310.5,
      limit_usd: 500,
      period: "monthly",
    },
  },
  prompt_cache: {
    warm: false,
    caching_observed: true,
    ttl: "5m",
    expires_at: null,
    requests: 40,
    misses: 3,
    hit_ratio: 0.81,
    cache_write_tokens: 38200,
    recache_tokens_if_cold: 96300,
    last_miss_cause: { causes: ["tools_changed"] },
  },
  pr: {
    number: 128,
    url: "https://github.com/example/chyron/pull/128",
    review_state: "changes_requested",
  },
  worktree: {
    name: "gpu-flake",
    path: "/home/user/projects/chyron-gpu-flake",
    branch: "fix/gpu-flake",
    original_cwd: "/home/user/projects/chyron",
    original_branch: "main",
  },
  agent: { name: "reviewer" },
};

const states = [
  ["calm", calm],
  ["busy", busy],
];
const width = 140;

const basic = [
  "#484f58", "#ff7b72", "#3fb950", "#d29922",
  "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
  "#6e7681", "#ffa198", "#56d364", "#e3b341",
  "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
];

function indexed(index) {
  if (index < 16) return basic[index];
  if (index >= 232) {
    const level = 8 + (index - 232) * 10;
    return `rgb(${level},${level},${level})`;
  }
  const value = index - 16;
  const channel = (component) => (component === 0 ? 0 : 55 + component * 40);
  return `rgb(${channel(Math.floor(value / 36))},${channel(Math.floor(value / 6) % 6)},${channel(value % 6)})`;
}

function parse(ansi) {
  const lines = [];
  let spans = [];
  let style = {};
  let link = "";
  let text = "";
  const flush = () => {
    if (text) spans.push({ text, ...style, link });
    text = "";
  };
  for (let position = 0; position < ansi.length; ) {
    if (ansi.startsWith("\x1b[", position)) {
      flush();
      const end = ansi.indexOf("m", position);
      const codes = ansi.slice(position + 2, end).split(";").map(Number);
      for (let index = 0; index < codes.length; index++) {
        const code = codes[index];
        if (code === 0) style = {};
        else if (code === 1) style.bold = true;
        else if (code === 2) style.dim = true;
        else if (code === 3) style.italic = true;
        else if (code === 4) style.underline = true;
        else if (code === 7) style.reverse = true;
        else if (code === 9) style.strike = true;
        else if (code >= 30 && code <= 37) style.fg = basic[code - 30];
        else if (code >= 90 && code <= 97) style.fg = basic[code - 82];
        else if (code >= 40 && code <= 47) style.bg = basic[code - 40];
        else if (code >= 100 && code <= 107) style.bg = basic[code - 92];
        else if (code === 38 || code === 48) {
          const key = code === 38 ? "fg" : "bg";
          if (codes[index + 1] === 5) {
            style[key] = indexed(codes[index + 2]);
            index += 2;
          } else {
            style[key] = `rgb(${codes[index + 2]},${codes[index + 3]},${codes[index + 4]})`;
            index += 4;
          }
        }
      }
      style = { ...style };
      position = end + 1;
    } else if (ansi.startsWith("\x1b]8;;", position)) {
      flush();
      const end = ansi.indexOf("\x1b\\", position);
      link = ansi.slice(position + 5, end);
      position = end + 2;
    } else if (ansi[position] === "\n") {
      flush();
      lines.push(spans);
      spans = [];
      position += 1;
    } else {
      const character = String.fromCodePoint(ansi.codePointAt(position));
      text += character;
      position += character.length;
    }
  }
  flush();
  lines.push(spans);
  return lines;
}

const columns = (text) =>
  [...text].reduce(
    (total, character) =>
      total +
      (/\p{Extended_Pictographic}/u.test(character)
        ? 2
        : /[‍️̀-ͯ]/u.test(character)
          ? 0
          : 1),
    0,
  );

const escape = (text) =>
  text.replace(
    /[&<>"]/g,
    (character) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[character],
  );

function svgDocument(lines, foreground, background) {
  const cell = 8.4;
  const rowHeight = 22;
  const padding = 16;
  const maxWidth = Math.max(
    ...lines.map((spans) =>
      spans.reduce((total, span) => total + columns(span.text), 0),
    ),
  );
  const parts = [];
  lines.forEach((spans, row) => {
    let column = 0;
    const y = padding + row * rowHeight;
    for (const span of spans) {
      const spanColumns = columns(span.text);
      let fg = span.fg ?? foreground;
      let bg = span.bg;
      if (span.reverse) {
        [fg, bg] = [bg ?? background, fg];
      }
      const x = padding + column * cell;
      if (bg) {
        parts.push(
          `<rect x="${x}" y="${y}" width="${(spanColumns * cell).toFixed(1)}" height="${rowHeight}" fill="${bg}"/>`,
        );
      }
      const decoration = [
        span.underline && "underline",
        span.strike && "line-through",
      ]
        .filter(Boolean)
        .join(" ");
      const glyphs = [];
      for (const character of span.text) {
        if (glyphs.length && columns(character) === 0) {
          glyphs[glyphs.length - 1].text += character;
        } else {
          glyphs.push({ text: character, width: columns(character) });
        }
      }
      let offset = 0;
      const tspans = glyphs
        .map((glyph) => {
          const element = `<tspan x="${(x + offset * cell).toFixed(1)}">${escape(glyph.text)}</tspan>`;
          offset += glyph.width;
          return element;
        })
        .join("");
      parts.push(
        `<text y="${y + 15.5}" fill="${fg}"${span.bold ? ' font-weight="700"' : ""}${span.italic ? ' font-style="italic"' : ""}${span.dim ? ' opacity="0.55"' : ""}${decoration ? ` text-decoration="${decoration}"` : ""} xml:space="preserve">${tspans}</text>`,
      );
      column += spanColumns;
    }
  });
  const totalWidth = Math.ceil(padding * 2 + maxWidth * cell);
  const totalHeight = padding * 2 + lines.length * rowHeight;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${totalWidth}" height="${totalHeight}" viewBox="0 0 ${totalWidth} ${totalHeight}" font-family="ui-monospace,SFMono-Regular,Menlo,Consolas,monospace" font-size="14"><rect width="100%" height="100%" rx="8" fill="${background}"/>${parts.join("")}</svg>\n`;
}

const scratch = mkdtempSync(join(tmpdir(), "chyron-themes-"));
try {
  const inputPath = join(scratch, "input.json");
  mkdirSync(join(scratch, "bin"));
  writeFileSync(join(scratch, "bin/hostname"), "#!/bin/sh\necho devbox\n", {
    mode: 0o755,
  });
  writeFileSync(inputPath, JSON.stringify(busy));

  const environment = (config, state) => ({
    HOME: scratch,
    XDG_CACHE_HOME: scratch,
    CHYRON_CONFIG: config,
    CHYRON_NOW: String(now),
    COLUMNS: String(width),
    COLORTERM: "truecolor",
    TZ: "UTC",
    SSH_CONNECTION: state === "busy" ? "1 2 3 4" : "",
    PATH: `${join(scratch, "bin")}:${process.env.PATH}`,
  });

  mkdirSync(join(root, "docs/themes"), { recursive: true });
  for (const file of readdirSync(join(root, "themes")).sort()) {
    const name = basename(file, ".toml");
    const config = join(root, "themes", file);
    execFileSync(binary, ["check", "--config", config, "--input", inputPath], {
      stdio: ["ignore", "ignore", "inherit"],
      env: environment(config, "calm"),
    });
    const lines = [];
    for (const [state, payload] of states) {
      const ansi = execFileSync(binary, [], {
        input: JSON.stringify(payload),
        env: environment(config, state),
      }).toString();
      lines.push([{ text: state, fg: "#6e7681", italic: true }]);
      lines.push(...parse(ansi));
    }
    writeFileSync(
      join(root, "docs/themes", `${name}.svg`),
      svgDocument(lines, "#e6edf3", "#0d1117"),
    );
  }

  mkdirSync(join(root, "docs/colors"), { recursive: true });
  for (const file of readdirSync(join(root, "colors"))
    .filter((name) => name !== "terminal.toml")
    .sort()) {
    const name = basename(file, ".toml");
    const color = (role) =>
      readFileSync(join(root, "colors", file), "utf8").match(
        new RegExp(`^${role} = "(.*)"`, "m"),
      )[1];
    const ansi = execFileSync(binary, ["--theme", "power", "--colors", name], {
      input: JSON.stringify(busy),
      env: environment(join(scratch, "absent.toml"), "calm"),
    }).toString();
    writeFileSync(
      join(root, "docs/colors", `${name}.svg`),
      svgDocument(parse(ansi), color("ink"), color("paper")),
    );
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
