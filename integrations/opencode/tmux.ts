import { execFile } from "node:child_process";
import { Plugin } from "@opencode/plugin/tui";

const CHYRON_COMMAND = "__CHYRON_COMMAND__";

function setTmuxState(state: "working" | "blocked" | "done" | "clear") {
	if (!process.env.TMUX_PANE) {
		return;
	}
	execFile(CHYRON_COMMAND, ["tmux-state", state], { timeout: 500 }, () => {});
}

function eventSession(data: unknown): string | undefined {
	const fields = data as { sessionID?: string; form?: { sessionID?: string } } | undefined;
	return fields?.sessionID ?? fields?.form?.sessionID;
}

export default Plugin.define({
	id: "chyron.tmux",
	setup(context) {
		const stop = context.data.listen(({ details }) => {
			const route = context.ui.router.current();
			if (route.type !== "session" || eventSession(details.data) !== route.sessionID) {
				return;
			}
			switch (details.type) {
				case "session.execution.started":
				case "permission.replied":
				case "form.replied":
				case "form.cancelled":
					setTmuxState("working");
					break;
				case "permission.asked":
				case "form.created":
					setTmuxState("blocked");
					break;
				case "session.execution.succeeded":
				case "session.execution.failed":
					setTmuxState("done");
					break;
				case "session.execution.interrupted":
					setTmuxState("clear");
					break;
			}
		});
		return () => {
			stop();
			setTmuxState("clear");
		};
	},
});
