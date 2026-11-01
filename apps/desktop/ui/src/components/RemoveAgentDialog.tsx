import type { AgentDto } from "../api/types";
import { ConfirmDialog } from "./ConfirmDialog";
import { useAgentCommands } from "./useAgentCommands";

/**
 * The question the Agent menu's Remove asks. Removal is final, so nothing happens before the answer; the Core
 * still refuses it while the Agent may have a live session, and its reason reaches the person as the outcome.
 */
export function RemoveAgentDialog({ agent, onClose }: { agent: AgentDto; onClose: () => void }) {
  const runCommand = useAgentCommands();
  return (
    <ConfirmDialog
      title="Remove agent?"
      confirmLabel="Remove agent"
      busyLabel="Removing…"
      destructive
      onConfirm={async () => void (await runCommand("remove", agent))}
      onClose={onClose}
    >
      <p>
        <strong>{agent.display_name}</strong> is removed from Cortex for good, with its console history. The project
        folder and its files are not touched.
      </p>
    </ConfirmDialog>
  );
}
