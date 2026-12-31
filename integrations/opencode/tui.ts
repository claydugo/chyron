import { execFile } from "node:child_process";
import { Plugin } from "@opencode/plugin/tui";
import { createElement, insert, setProp } from "@opentui/solid";
import { createEffect, createSignal, onCleanup } from "solid-js";

const CHYRON_COMMAND = "__CHYRON_COMMAND__";

type SpanStyle = {
	fg?: string;
	bg?: string;
	bold?: boolean;
	dim?: boolean;
	italic?: boolean;
	underline?: boolean;
	strikethrough?: boolean;
};

type StyledSegment = {
	text: string;
	style: SpanStyle;
};

type ModelRecord = {
	id?: string;
	providerID?: string;
	provider_id?: string;
	name?: string;
	limit?: { context?: number };
};

type TokenUsage = {
	input?: number;
	output?: number;
	reasoning?: number;
	cache?: { read?: number; write?: number };
};

type MessageRecord = {
	role?: string;
	tokens?: TokenUsage;
	model?: { id?: string; providerID?: string; provider_id?: string };
	modelID?: string;
	providerID?: string;
};

type SlotProps = {
	sessionID?: string;
};

type TuiContext = {
	location?: { directory?: string; project?: { directory?: string } };
	renderer?: { width?: number };
	data?: {
		location?: {
			default?: () => { directory?: string; project?: { directory?: string } } | undefined;
			model?: { list?: (location: unknown) => ModelRecord[] | undefined };
			vcs?: { info?: (location: unknown) => { branch?: { current?: string } } | undefined };
		};
		session?: {
			cost?: (sessionID: string) => number | undefined;
			message?: { list?: (sessionID: string) => MessageRecord[] | undefined };
		};
	};
	ui: {
		model?: {
			current?: () => { providerID?: string; modelID?: string; variant?: string } | undefined;
		};
		slot: (claim: { replace: string; render: (props: SlotProps) => unknown }) => () => void;
	};
};

const ANSI_16 = [
	"#000000",
	"#cd3131",
	"#0dbc79",
	"#e5e510",
	"#2472c8",
	"#bc3fbc",
	"#11a8cd",
	"#e5e5e5",
	"#666666",
	"#f14c4c",
	"#23d18b",
	"#f5f543",
	"#3b8eea",
	"#d670d6",
	"#29b8db",
	"#ffffff",
];

function hexByte(value: number): string {
	return Math.max(0, Math.min(255, value)).toString(16).padStart(2, "0");
}

function rgbHex(red: number, green: number, blue: number): string {
	return `#${hexByte(red)}${hexByte(green)}${hexByte(blue)}`;
}

function ansi256Hex(index: number): string | undefined {
	if (index < 0 || index > 255) {
		return undefined;
	}
	if (index < 16) {
		return ANSI_16[index];
	}
	if (index >= 232) {
		const gray = 8 + (index - 232) * 10;
		return rgbHex(gray, gray, gray);
	}
	const cube = index - 16;
	const levels = [0, 95, 135, 175, 215, 255];
	const red = levels[Math.floor(cube / 36)] ?? 0;
	const green = levels[Math.floor((cube % 36) / 6)] ?? 0;
	const blue = levels[cube % 6] ?? 0;
	return rgbHex(red, green, blue);
}

function applySgr(codes: number[], style: SpanStyle): SpanStyle {
	const next: SpanStyle = { ...style };
	if (codes.length === 0) {
		return {};
	}
	for (let index = 0; index < codes.length; index += 1) {
		const code = codes[index] ?? 0;
		if (code === 0) {
			delete next.fg;
			delete next.bg;
			delete next.bold;
			delete next.dim;
			delete next.italic;
			delete next.underline;
			delete next.strikethrough;
		} else if (code === 1) {
			next.bold = true;
		} else if (code === 2) {
			next.dim = true;
		} else if (code === 3) {
			next.italic = true;
		} else if (code === 4) {
			next.underline = true;
		} else if (code === 9) {
			next.strikethrough = true;
		} else if (code === 22) {
			delete next.bold;
			delete next.dim;
		} else if (code === 23) {
			delete next.italic;
		} else if (code === 24) {
			delete next.underline;
		} else if (code === 29) {
			delete next.strikethrough;
		} else if (code >= 30 && code <= 37) {
			next.fg = ANSI_16[code - 30];
		} else if (code === 39) {
			delete next.fg;
		} else if (code >= 40 && code <= 47) {
			next.bg = ANSI_16[code - 40];
		} else if (code === 49) {
			delete next.bg;
		} else if (code >= 90 && code <= 97) {
			next.fg = ANSI_16[code - 90 + 8];
		} else if (code >= 100 && code <= 107) {
			next.bg = ANSI_16[code - 100 + 8];
		} else if (code === 38 || code === 48) {
			const isForeground = code === 38;
			const mode = codes[index + 1];
			if (mode === 2 && index + 4 < codes.length) {
				const hex = rgbHex(codes[index + 2] ?? 0, codes[index + 3] ?? 0, codes[index + 4] ?? 0);
				if (isForeground) {
					next.fg = hex;
				} else {
					next.bg = hex;
				}
				index += 4;
			} else if (mode === 5 && index + 2 < codes.length) {
				const hex = ansi256Hex(codes[index + 2] ?? 0);
				if (hex) {
					if (isForeground) {
						next.fg = hex;
					} else {
						next.bg = hex;
					}
				}
				index += 2;
			}
		}
	}
	return next;
}

function parseAnsiLine(line: string): StyledSegment[] {
	const cleaned = line.replace(/\x1b\]8;;[^\x07\x1b]*(?:\x07|\x1b\\)/g, "");
	const segments: StyledSegment[] = [];
	const pattern = /\x1b\[([0-9;]*)m/g;
	let style: SpanStyle = {};
	let cursor = 0;
	for (const match of cleaned.matchAll(pattern)) {
		const offset = match.index ?? 0;
		if (offset > cursor) {
			segments.push({ text: cleaned.slice(cursor, offset), style: { ...style } });
		}
		const raw = match[1] ?? "";
		const codes = raw.length === 0 ? [0] : raw.split(";").map((part) => Number.parseInt(part, 10) || 0);
		style = applySgr(codes, style);
		cursor = offset + match[0].length;
	}
	if (cursor < cleaned.length) {
		segments.push({ text: cleaned.slice(cursor), style: { ...style } });
	}
	return segments;
}

function parseAnsiLines(output: string): StyledSegment[][] {
	const trimmed = output.replace(/\r?\n$/, "");
	if (!trimmed) {
		return [];
	}
	return trimmed.split(/\r?\n/).map(parseAnsiLine);
}

function latestUsage(messages: MessageRecord[]): {
	tokens: TokenUsage;
	modelID?: string;
	providerID?: string;
} | undefined {
	for (let index = messages.length - 1; index >= 0; index -= 1) {
		const message = messages[index];
		if (!message?.tokens) {
			continue;
		}
		const tokens = message.tokens;
		const total =
			(tokens.input ?? 0) +
			(tokens.output ?? 0) +
			(tokens.reasoning ?? 0) +
			(tokens.cache?.read ?? 0) +
			(tokens.cache?.write ?? 0);
		if (total > 0) {
			return {
				tokens,
				modelID: message.model?.id ?? message.modelID,
				providerID: message.model?.providerID ?? message.model?.provider_id ?? message.providerID,
			};
		}
	}
	return undefined;
}

function buildPayload(context: TuiContext, sessionID: string | undefined): string {
	const location = context.location ?? context.data?.location?.default?.();
	const selected = context.ui.model?.current?.();
	const messages = sessionID ? (context.data?.session?.message?.list?.(sessionID) ?? []) : [];
	const usage = latestUsage(messages);
	const modelID = selected?.modelID ?? usage?.modelID ?? "";
	const providerID = selected?.providerID ?? usage?.providerID ?? "";
	const models = location ? (context.data?.location?.model?.list?.(location) ?? []) : [];
	const matchedModel = models.find(
		(item) =>
			item.id === modelID &&
			(!providerID || item.providerID === providerID || item.provider_id === providerID),
	);
	const contextSize = matchedModel?.limit?.context ?? 0;
	const tokens = usage?.tokens;
	const usedTokens = tokens
		? (tokens.input ?? 0) +
			(tokens.output ?? 0) +
			(tokens.reasoning ?? 0) +
			(tokens.cache?.read ?? 0) +
			(tokens.cache?.write ?? 0)
		: 0;
	const usedPercentage = contextSize > 0 && usedTokens > 0 ? (usedTokens / contextSize) * 100 : undefined;
	const costUsd = sessionID ? (context.data?.session?.cost?.(sessionID) ?? 0) : 0;
	const branch = location ? context.data?.location?.vcs?.info?.(location)?.branch?.current : undefined;
	const payload: Record<string, unknown> = {
		model: {
			id: modelID,
			display_name: matchedModel?.name ?? modelID,
			provider: providerID || undefined,
		},
		workspace: {
			current_dir: location?.directory ?? process.cwd(),
			project_dir: location?.project?.directory ?? location?.directory ?? process.cwd(),
			branch: branch || undefined,
		},
	};
	if (selected?.variant) {
		payload.effort = { level: selected.variant };
	}
	if (contextSize > 0 || usedTokens > 0) {
		payload.context_window = {
			context_window_size: contextSize > 0 ? contextSize : undefined,
			context_tokens: usedTokens > 0 ? usedTokens : undefined,
			used_percentage: usedPercentage,
			current_usage: tokens
				? {
						input_tokens: tokens.input ?? 0,
						output_tokens: tokens.output ?? 0,
						cache_read_input_tokens: tokens.cache?.read ?? 0,
						cache_creation_input_tokens: tokens.cache?.write ?? 0,
					}
				: undefined,
		};
	}
	if (costUsd > 0) {
		payload.cost = { total_cost_usd: costUsd };
	}
	return JSON.stringify(payload);
}

function renderChyron(
	payload: string,
	columns: number,
	onResult: (lines: StyledSegment[][]) => void,
) {
	const child = execFile(
		CHYRON_COMMAND,
		["--columns", String(Math.max(40, columns))],
		{
			env: { ...process.env, COLORTERM: "truecolor" },
			timeout: 500,
			maxBuffer: 256 * 1024,
		},
		(error, stdout) => {
			if (!error && stdout) {
				onResult(parseAnsiLines(stdout));
			}
		},
	);
	child.stdin?.end(payload);
}

export default Plugin.define({
	id: "chyron.tui",
	setup(context: TuiContext) {
		return context.ui.slot({
			replace: "prompt.footer",
			render(slot: SlotProps) {
				const [lines, setLines] = createSignal<StyledSegment[][]>([]);
				const [tick, setTick] = createSignal(0);
				let lastKey = "";
				let requestId = 0;

				const timer = setInterval(() => {
					setTick((value) => value + 1);
				}, 10_000);
				onCleanup(() => {
					clearInterval(timer);
				});

				createEffect(() => {
					const currentTick = tick();
					const payload = buildPayload(context, slot?.sessionID);
					const rawWidth = context.renderer?.width ?? 100;
					const columns = Math.max(40, rawWidth - 4);
					const key = `${currentTick}:${columns}:${payload}`;
					if (key === lastKey) {
						return;
					}
					lastKey = key;
					const activeRequest = ++requestId;
					renderChyron(payload, columns, (parsed) => {
						if (activeRequest === requestId) {
							setLines(parsed);
						}
					});
				});

				const container = createElement("box");
				setProp(container, "flexDirection", "column");
				insert(container, () =>
					lines().map((segments) => {
						const row = createElement("text");
						for (const segment of segments) {
							const span = createElement("span");
							if (Object.keys(segment.style).length > 0) {
								setProp(span, "style", segment.style);
							}
							insert(span, segment.text);
							insert(row, span);
						}
						return row;
					}),
				);
				return container;
			},
		});
	},
});
