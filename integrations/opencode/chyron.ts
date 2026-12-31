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
		const isChildSession = (data: Record<string, unknown> | undefined) => {
			if (!data) {
				return false;
			}
			const info = data.info as Record<string, unknown> | undefined;
			const sessionID =
				typeof data.sessionID === "string"
					? data.sessionID
					: typeof info?.id === "string"
						? info.id
						: "";
			const parentID =
				typeof data.parentID === "string"
					? data.parentID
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
					const data =
						"data" in event && event.data && typeof event.data === "object"
							? (event.data as Record<string, unknown>)
							: undefined;
					if (isChildSession(data)) {
						continue;
					}
					if (event.type === "session.idle") {
						setTmuxState("done");
					} else if (event.type === "permission.asked" || event.type === "form.created") {
						setTmuxState("blocked");
					} else if (
						event.type === "permission.replied" ||
						event.type === "form.replied" ||
						event.type === "form.cancelled"
					) {
						setTmuxState("working");
					} else if (event.type === "session.status") {
						const status = event.data.status.type;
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
