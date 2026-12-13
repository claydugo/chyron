import { execFile, execFileSync } from "node:child_process";
import type { AssistantMessage } from "@earendil-works/pi-ai";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth } from "@earendil-works/pi-tui";

const CHYRON_COMMAND = "__CHYRON_COMMAND__";

function setTmuxState(state: "working" | "blocked" | "done" | "clear") {
	if (!process.env.TMUX_PANE) {
		return;
	}
	execFile(CHYRON_COMMAND, ["tmux-state", state], { timeout: 500 }, () => {});
}

export default function (pi: ExtensionAPI) {
	let enabled = true;
	let startedAt = Date.now();

	const attachFooter = (ctx: ExtensionContext) => {
		if (!ctx.hasUI) {
			return;
		}
		if (!enabled) {
			ctx.ui.setFooter(undefined);
			return;
		}

		ctx.ui.setFooter((tui, _theme, footerData) => {
			let cachedKey = "";
			let cachedLines: string[] = [];

			const unsubscribe = footerData.onBranchChange(() => {
				cachedKey = "";
				tui.requestRender();
			});

			return {
				dispose: unsubscribe,
				invalidate() {
					cachedKey = "";
				},
				render(width: number): string[] {
					const sessionManager = ctx.sessionManager;
					const entries = sessionManager.getEntries();
					const sessionId = sessionManager.getSessionId();
					const leafId = sessionManager.getLeafId() ?? "";
					const sessionName = sessionManager.getSessionName() ?? "";
					const branch = footerData.getGitBranch() ?? "";
					const model = ctx.model;
					const thinkingLevel = pi.getThinkingLevel();
					const contextUsage = ctx.getContextUsage();
					const bucket = Math.floor(Date.now() / 5000);
					const extensionStatuses = Array.from(footerData.getExtensionStatuses().entries())
						.sort(([left], [right]) => left.localeCompare(right))
						.map(([, text]) => text.replace(/[\r\n\t]+/g, " ").trim())
						.filter(Boolean);

					const key = [
						width,
						sessionId,
						leafId,
						entries.length,
						sessionName,
						branch,
						model?.id ?? "",
						thinkingLevel,
						contextUsage?.tokens ?? "",
						contextUsage?.percent ?? "",
						bucket,
						extensionStatuses.join("|"),
					].join("\0");

					if (key === cachedKey) {
						return cachedLines;
					}

					try {
						let totalInput = 0;
						let totalOutput = 0;
						let totalCost = 0;
						let latestUsage: AssistantMessage["usage"] | undefined;

						const addUsage = (usage: Partial<AssistantMessage["usage"]> | undefined) => {
							if (!usage) {
								return;
							}
							totalInput += usage.input ?? 0;
							totalOutput += usage.output ?? 0;
							totalCost += usage.cost?.total ?? 0;
						};

						for (const entry of entries) {
							if (entry.type === "message" && entry.message.role === "assistant") {
								const assistant = entry.message as AssistantMessage;
								addUsage(assistant.usage);
								if (assistant.usage) {
									latestUsage = assistant.usage;
								}
							} else if (
								(entry.type === "usage" ||
									entry.type === "branch_summary" ||
									entry.type === "compaction") &&
								"usage" in entry &&
								entry.usage
							) {
								addUsage(entry.usage);
							} else if (
								entry.type === "message" &&
								entry.message.role === "toolResult" &&
								"usage" in entry.message &&
								entry.message.usage
							) {
								addUsage(entry.message.usage);
							}
						}

						const headerTimestamp = sessionManager.getHeader()?.timestamp;
						const parsedStart = headerTimestamp ? Date.parse(headerTimestamp) : Number.NaN;
						const sessionStart = Number.isFinite(parsedStart) ? parsedStart : startedAt;
						const contextWindow = contextUsage?.contextWindow ?? model?.contextWindow ?? 0;
						const usedPercentage = contextUsage?.percent ?? null;
						const remainingPercentage =
							usedPercentage === null ? null : Math.max(0, 100 - usedPercentage);
						const cwd = sessionManager.getCwd() || ctx.cwd;

						const payload = {
							product: "pi",
							cwd,
							session_id: sessionId,
							session_name: sessionName || undefined,
							transcript_path: sessionManager.getSessionFile() ?? undefined,
							model: model
								? {
										id: model.id,
										display_name: model.name || model.id,
									}
								: undefined,
							effort:
								thinkingLevel && thinkingLevel !== "off"
									? { level: thinkingLevel }
									: undefined,
							thinking: { enabled: thinkingLevel !== "off" },
							workspace: {
								current_dir: cwd,
								project_dir: cwd,
							},
							vcs: branch ? { branch } : undefined,
							context_window: {
								total_input_tokens: contextUsage?.tokens ?? totalInput,
								total_output_tokens: totalOutput,
								context_window_size: contextWindow,
								used_percentage: usedPercentage,
								remaining_percentage: remainingPercentage,
								current_usage: latestUsage
									? {
											input_tokens: latestUsage.input ?? 0,
											output_tokens: latestUsage.output ?? 0,
											cache_creation_input_tokens: latestUsage.cacheWrite ?? 0,
											cache_read_input_tokens: latestUsage.cacheRead ?? 0,
										}
									: null,
							},
							cost: {
								total_cost_usd: totalCost,
								total_duration_ms: Math.max(0, Date.now() - sessionStart),
							},
							terminal_width: width,
						};

						const rendered = execFileSync(CHYRON_COMMAND, [], {
							input: JSON.stringify(payload),
							encoding: "utf8",
							timeout: 500,
							stdio: ["pipe", "pipe", "ignore"],
							env: { ...process.env, COLUMNS: String(width) },
						});
						const lines = rendered
							.split("\n")
							.filter((line) => line.length > 0)
							.map((line) => truncateToWidth(line, width));
						if (extensionStatuses.length > 0) {
							lines.push(truncateToWidth(extensionStatuses.join(" "), width));
						}
						cachedKey = key;
						cachedLines = lines;
					} catch {
						cachedKey = key;
					}

					return cachedLines;
				},
			};
		});
	};

	pi.on("session_start", (_event, ctx) => {
		startedAt = Date.now();
		attachFooter(ctx);
	});

	pi.on("session_switch", (_event, ctx) => {
		startedAt = Date.now();
		attachFooter(ctx);
	});

	pi.on("agent_start", () => {
		setTmuxState("working");
	});

	pi.on("agent_end", () => {
		setTmuxState("done");
	});

	pi.on("session_shutdown", () => {
		setTmuxState("clear");
	});

	pi.registerCommand("chyron", {
		description: "Toggle the chyron status bar",
		handler: async (_args, ctx) => {
			enabled = !enabled;
			attachFooter(ctx);
			ctx.ui.notify(enabled ? "chyron footer enabled" : "default footer restored", "info");
		},
	});
}
