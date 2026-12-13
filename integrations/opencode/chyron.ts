import { execFile } from "node:child_process";
import { Plugin } from "@opencode/plugin";

const CHYRON_COMMAND = "__CHYRON_COMMAND__";

function setTmuxState(state: "working" | "blocked" | "done" | "clear") {
	if (!process.env.TMUX_PANE) {
		return;
	}
	execFile(CHYRON_COMMAND, ["tmux-state", state], { timeout: 500 }, () => {});
}

export default Plugin.define({
	id: "chyron",
	setup(ctx) {
		const controller = new AbortController();
		const childSessions = new Set<string>();
		const isChildSession = (properties: Record<string, unknown> | undefined) => {
			if (!properties) {
				return false;
			}
			const info = properties.info as Record<string, unknown> | undefined;
			const sessionID =
				typeof properties.sessionID === "string"
					? properties.sessionID
					: typeof info?.id === "string"
						? info.id
						: "";
			const parentID =
				typeof properties.parentID === "string"
					? properties.parentID
					: typeof info?.parentID === "string"
						? info.parentID
						: "";
			if (sessionID && parentID) {
				childSessions.add(sessionID);
				return true;
			}
			return Boolean(sessionID && childSessions.has(sessionID));
		};
		void (async () => {
			try {
				for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
					const kind = typeof event?.type === "string" ? event.type : "";
					const properties = event?.properties as Record<string, unknown> | undefined;
					if (isChildSession(properties)) {
						continue;
					}
					if (kind === "session.idle") {
						setTmuxState("done");
					} else if (kind === "permission.asked" || kind === "question.asked") {
						setTmuxState("blocked");
					} else if (kind === "permission.replied" || kind === "question.replied") {
						setTmuxState("working");
					} else if (kind === "session.status") {
						const status = (properties?.status as { type?: string } | undefined)?.type;
						if (status === "idle") {
							setTmuxState("done");
						} else if (status === "busy" || status === "retry") {
							setTmuxState("working");
						}
					}
				}
			} catch {
				if (!controller.signal.aborted) {
					setTmuxState("clear");
				}
			}
		})();
		return () => {
			controller.abort();
			setTmuxState("clear");
		};
	},
});
