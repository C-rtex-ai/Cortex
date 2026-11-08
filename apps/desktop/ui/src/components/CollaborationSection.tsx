import { useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type {
  CollaborationDto,
  CollaborationMessageDto,
  CollaborationStanding,
  DelegationDto,
  DelegationState,
  ErrorDto,
  ParticipantDto,
} from "../api/types";
import { plainError } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useCollaboration } from "../state/CollaborationProvider";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import styles from "./CollaborationSection.module.css";
import { ErrorNotice } from "./ErrorNotice";

/** What each standing says to a person, and what to do about it. */
const STANDING: Record<CollaborationStanding, string> = {
  joined: "Joined",
  needs_restart: "Restart to join",
  not_running: "Joins when started",
  unsupported: "Runtime not supported",
  terminal: "Terminal mode, not eligible",
};

const DELEGATION: Record<DelegationState, string> = {
  waiting: "Waiting for the agent",
  running: "Running",
  completed: "Completed",
  awaiting_approval: "Answered, awaiting your approval",
  failed: "Failed",
  cancelled: "Cancelled",
};

/** One line of what the switch is doing now, from the Core's answer. */
function summary(collaboration: CollaborationDto): string {
  if (!collaboration.enabled) return "Off for this project";
  // On, but something is missing now (for example the MCP server is off): a restart cannot fix it, so none is offered.
  if (collaboration.problem) return "On · not working now";
  const total = collaboration.participants.length;
  if (total === 0) return "On · no agents in this project";
  const joined = collaboration.participants.filter((participant) => participant.standing === "joined").length;
  const waiting = collaboration.participants.filter((participant) => participant.standing === "needs_restart").length;
  return [`On`, `${joined} of ${total} joined`, waiting > 0 ? `${waiting} to restart` : null]
    .filter(Boolean)
    .join(" · ");
}

/** The start of a text, on one line. */
function oneLine(text: string, max = 120): string {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}

function Participant({
  participant,
  blocked,
  onRestart,
}: {
  participant: ParticipantDto;
  /** Collaboration cannot work now, so a restart would not make the agent join. */
  blocked: boolean;
  onRestart: () => void;
}) {
  const waitingToJoin = participant.standing === "needs_restart";
  return (
    <li className={styles.row}>
      <span className={styles.name} title={participant.agent_id}>
        {participant.display_name}
      </span>
      <span className={styles.meta}>{participant.runtime_id}</span>
      <span className={participant.standing === "joined" ? styles.joined : styles.standing}>
        {waitingToJoin && blocked ? "Cannot join yet" : STANDING[participant.standing]}
      </span>
      {waitingToJoin && !blocked ? (
        <Button
          size="sm"
          aria-label={`Restart ${participant.display_name} to join`}
          title="Stops the agent and starts it again with the collaboration skill"
          onClick={onRestart}
        >
          Restart
        </Button>
      ) : null}
    </li>
  );
}

function Delegation({ delegation }: { delegation: DelegationDto }) {
  const failed = delegation.state === "failed" || delegation.state === "cancelled";
  return (
    <li className={styles.entry}>
      <div className={styles.row}>
        <span className={styles.name} title={delegation.title}>
          {delegation.from_name} → {delegation.to_name}
        </span>
        <span className={failed ? styles.failure : styles.standing}>{DELEGATION[delegation.state]}</span>
      </div>
      <p className={styles.note}>Delegated: {delegation.title}</p>
      {delegation.reason ? <p className={`${styles.note} ${styles.failure}`}>{delegation.reason}</p> : null}
      {delegation.answer ? (
        <details className={styles.answer}>
          <summary>Answer of {delegation.to_name}</summary>
          <pre>{delegation.answer}</pre>
        </details>
      ) : null}
    </li>
  );
}

function Message({ message, names }: { message: CollaborationMessageDto; names: Map<string, string> }) {
  const name = (id: string | null) => (id === null ? "?" : (names.get(id) ?? id));
  const from = message.from_kind === "core" ? "Cortex" : message.from_kind === "user" ? "You" : name(message.from_agent_id);
  return (
    <li className={styles.entry}>
      <div className={styles.row}>
        <span className={styles.name}>
          {from} → {name(message.to_agent_id)}
        </span>
        <span className={styles.meta}>{message.kind}</span>
        <span className={message.state === "EXPIRED" ? styles.failure : styles.standing}>
          {message.state === "PENDING" ? "Waiting to be read" : message.state === "ACKED" ? "Read" : "Expired unread"}
        </span>
      </div>
      <p className={styles.note}>{oneLine(message.preview)}</p>
    </li>
  );
}

/**
 * The collaboration skill (WIT-22, S14): the one switch that lets the agents of a project see each other, message each
 * other and hand work over, who takes part and how each stands, and the latest delegations and messages. It lives in
 * Settings › Skills and in the first-run setup of Runtimes. Turning it on asks first: Cortex then writes the skill into
 * its data folder and puts it and the `cortex` command in the sessions it starts from then on.
 */
export function CollaborationSection({ whenNoProject = null }: { whenNoProject?: ReactNode } = {}) {
  const { restartAgent } = useAgents();
  const { projects, projectId, choose, collaboration, error, changing, setEnabled } = useCollaboration();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [open, setOpen] = useState(true);
  const [confirming, setConfirming] = useState(false);

  if (projectId === null) return <>{whenNoProject}</>;
  const names = new Map((collaboration?.participants ?? []).map((agent) => [agent.agent_id, agent.display_name]));
  const blocked = collaboration !== null && !collaboration.enabled && collaboration.problem !== null;
  // A variable, not a literal in the JSX: the notice may or may not take a `category`, depending on the ErrorNotice.
  const problemNotice = collaboration?.problem ? { ...collaboration.problem, category: "user" as const } : null;

  const change = async (enabled: boolean) => {
    setFailure(null);
    try {
      await setEnabled(enabled);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    }
  };
  // Turning on writes the skill and changes what new sessions get: it asks first. Turning off only stops that.
  const toggle = () => {
    if (!collaboration) return;
    if (collaboration.enabled) void change(false);
    else setConfirming(true);
  };
  const projectName = projects.find((project) => project.project_id === projectId)?.name ?? projectId;
  const restart = async (agentId: string) => {
    setFailure(null);
    try {
      await restartAgent(agentId);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    }
  };

  const activity = [
    ...(collaboration?.delegations ?? []).map((delegation) => ({ at: delegation.created_at, delegation })),
    ...(collaboration?.messages ?? []).map((message) => ({ at: message.sent_at, message })),
  ]
    .sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : 0))
    .slice(0, 8);

  return (
    <section className={styles.section} aria-label="Collaboration skill">
      <div className={styles.head}>
        <h2 className={styles.title}>Collaboration skill</h2>
        <button
          type="button"
          role="switch"
          aria-checked={collaboration?.enabled ?? false}
          aria-label="Collaboration skill"
          className={styles.switch}
          disabled={!collaboration || changing || blocked}
          title={
            blocked && collaboration?.problem
              ? plainError({ ...collaboration.problem, category: "user" }).title
              : "Lets the agents of this project message each other and hand work over"
          }
          onClick={toggle}
        >
          <span className={styles.knob} aria-hidden="true" />
          <span className={styles.switchText}>{collaboration?.enabled ? "Turn off" : "Turn on"}</span>
        </button>
      </div>
      <div className={styles.sub}>
        {projects.length > 1 ? (
          <select
            className={styles.project}
            aria-label="Project of the collaboration"
            value={projectId}
            onChange={(event) => choose(event.target.value)}
          >
            {projects.map((project) => (
              <option key={project.project_id} value={project.project_id}>
                {project.name}
              </option>
            ))}
          </select>
        ) : (
          <span className={styles.meta}>{projects[0]?.name}</span>
        )}
        <span className={styles.state} aria-live="polite">
          {collaboration ? summary(collaboration) : error ? "Unavailable" : "Loading…"}
        </span>
      </div>
      {problemNotice ? (
        <div className={styles.notice}>
          <ErrorNotice error={problemNotice} />
        </div>
      ) : null}
      {failure || error ? (
        <div className={styles.notice}>
          <ErrorNotice error={failure ?? (error as ErrorDto)} onDismiss={failure ? () => setFailure(null) : undefined} />
        </div>
      ) : null}
      {collaboration?.enabled ? (
        <>
          <button
            type="button"
            className={styles.disclosure}
            aria-expanded={open}
            onClick={() => setOpen((shown) => !shown)}
          >
            {open ? "Hide agents and activity" : "Show agents and activity"}
          </button>
          {open ? (
            <div className={styles.body}>
              {collaboration.participants.length === 0 ? (
                <p className={styles.note}>No agents in this project. Add an agent to take part.</p>
              ) : (
                <ul className={styles.list} aria-label="Agents of the collaboration">
                  {collaboration.participants.map((participant) => (
                    <Participant
                      key={participant.agent_id}
                      participant={participant}
                      blocked={collaboration.problem !== null}
                      onRestart={() => void restart(participant.agent_id)}
                    />
                  ))}
                </ul>
              )}
              {activity.length === 0 ? (
                <p className={styles.note}>No messages or delegations yet.</p>
              ) : (
                <ul className={styles.list} aria-label="Messages and delegations">
                  {activity.map((item) =>
                    "delegation" in item ? (
                      <Delegation key={item.delegation.delegation_id} delegation={item.delegation} />
                    ) : (
                      <Message key={item.message.message_id} message={item.message} names={names} />
                    ),
                  )}
                </ul>
              )}
            </div>
          ) : null}
        </>
      ) : null}
      {confirming && collaboration ? (
        <ConfirmDialog
          title={`Turn on collaboration for ${projectName}?`}
          confirmLabel="Turn on"
          busyLabel="Turning on…"
          onConfirm={() => change(true)}
          onClose={() => setConfirming(false)}
        >
          <p>
            Cortex writes the skill {collaboration.skill_name} {collaboration.skill_version} into its own data folder, then
            gives it and the <code>cortex</code> command to the agents of this project it starts from now on. With them,
            the agents can message each other and hand Tasks over; a delegated Task shows in Tasks like any other.
          </p>
          <p>
            Nothing outside Cortex&apos;s data folder changes, and no administrator rights are needed. Agents already
            running join after a restart. You can turn it off here at any time.
          </p>
        </ConfirmDialog>
      ) : null}
    </section>
  );
}
