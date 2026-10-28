import { Fragment, type ReactNode } from "react";

import type {
  AgentDto,
  AttemptDto,
  ModelDecisionDto,
  RouteChoiceDto,
  RouteExclusionDto,
  RoutingDecisionDto,
  RuntimeDto,
} from "../api/types";
import { runtimeLabel } from "../runtimes";
import { routedAgentLabel } from "../taskView";
import styles from "./RoutingDecision.module.css";

interface Context {
  agents: AgentDto[];
  runtimes: RuntimeDto[];
}

function choiceLabel(choice: RouteChoiceDto, { agents, runtimes }: Context): string {
  return `${routedAgentLabel(choice.agent_id, agents)} · ${runtimeLabel(choice.runtime_id, runtimes)}`;
}

function List({ title, items }: { title: string; items: ReactNode[] }) {
  return (
    <>
      <dt className={styles.key}>{title}</dt>
      <dd className={styles.value}>
        {items.length === 0 ? (
          <span className={styles.none}>None</span>
        ) : (
          <ul className={styles.list}>
            {items.map((item, index) => (
              <li key={index}>{item}</li>
            ))}
          </ul>
        )}
      </dd>
    </>
  );
}

function exclusionItems(excluded: RouteExclusionDto[], agents: AgentDto[]): ReactNode[] {
  return excluded.map((exclusion) => (
    <>
      <span className={styles.agent}>{routedAgentLabel(exclusion.agent_id, agents)}</span>
      {`: ${exclusion.message} `}
      <span className={styles.code}>{exclusion.rule ? `${exclusion.code}, rule ${exclusion.rule}` : exclusion.code}</span>
    </>
  ));
}

/** The Agents the Router excluded for a Task that waits, behind a disclosure like a decision's. */
export function WaitingExclusions({ excluded, agents }: { excluded: RouteExclusionDto[]; agents: AgentDto[] }) {
  return (
    <details className={styles.details}>
      <summary className={styles.summary}>
        <span className={styles.parts}>{`Router excluded ${excluded.length} agent${excluded.length === 1 ? "" : "s"}`}</span>
      </summary>
      <dl className={styles.body}>
        <List title="Excluded" items={exclusionItems(excluded, agents)} />
      </dl>
    </details>
  );
}

/** Who chose the model of an attempt (S13.1), short enough for the line. */
const MODEL_SOURCES: Record<ModelDecisionDto["source"], string> = {
  task: "named by the task",
  router: "router",
  default: "Default Model",
  fallback: "Default Model, router fallback",
};

function modelDetail(model: ModelDecisionDto): string {
  const latency = model.router_latency_ms === undefined ? "" : ` in ${(model.router_latency_ms / 1000).toFixed(1)} s`;
  const resolved = model.resolved ? `, resolved to ${model.resolved}` : "";
  const reused = model.reused_from ? ", reused from an earlier attempt" : "";
  switch (model.source) {
    case "task":
      return `${model.model}, named by the task${resolved}`;
    case "router":
      return `${model.model}, chosen by the router (it answered ${model.router_answer ?? "?"}${latency})${reused}${resolved}`;
    case "default":
      return `${model.model}, the Default Model: Automatic Decisions is off${resolved}`;
    case "fallback":
      return `${model.model}, the Default Model: the router could not decide${latency}${reused}${resolved}:`;
  }
}

/** How the Router chose the Agent of one attempt: the line says what it chose, the disclosure says why. */
export function RoutingDecision({
  attempt,
  routing,
  context,
}: {
  attempt: AttemptDto;
  routing: RoutingDecisionDto;
  context: Context;
}) {
  const { agents, runtimes } = context;
  const { selected, rule_applied: rule } = routing;
  const parts: ReactNode[] = [
    <span key="attempt" className={styles.attempt}>{`Attempt ${attempt.attempt_number}`}</span>,
    <span key="mode" className={styles.mode} title="Routing mode">
      {routing.mode}
    </span>,
    selected ? (
      <span key="selected" className={styles.selected}>
        {routedAgentLabel(selected.agent_id, agents)}
      </span>
    ) : (
      <span key="selected">No agent selected</span>
    ),
  ];
  if (selected) parts.push(<span key="runtime">{runtimeLabel(selected.runtime_id, runtimes)}</span>);
  if (rule) parts.push(<span key="rule">{`rule ${rule}`}</span>);
  const model = attempt.model;
  if (model) {
    parts.push(
      <span key="model" title="Model of the turn">
        {`${model.model} (${MODEL_SOURCES[model.source]})`}
      </span>,
    );
  }

  return (
    <details className={styles.details}>
      {/* The parts sit in an inner span: a flex summary loses the disclosure marker. */}
      <summary className={styles.summary}>
        <span className={styles.parts}>
          {parts.map((part, index) => (
            <Fragment key={index}>
              {index > 0 ? (
                <span className={styles.sep} aria-hidden="true">
                  ·
                </span>
              ) : null}
              {part}
            </Fragment>
          ))}
        </span>
      </summary>
      <dl className={styles.body}>
        {model ? (
          <>
            <dt className={styles.key}>Model</dt>
            <dd className={styles.value}>
              {modelDetail(model)}
              {model.fallback ? (
                <>
                  {" "}
                  <span className={styles.code}>{model.fallback}</span>
                </>
              ) : null}
            </dd>
          </>
        ) : null}
        {routing.selected_by ? (
          <>
            <dt className={styles.key}>Selected by</dt>
            <dd className={styles.value}>
              <span className={styles.code}>{routing.selected_by}</span>
            </dd>
          </>
        ) : null}
        <List title="Fallbacks" items={routing.fallbacks.map((choice) => choiceLabel(choice, context))} />
        <List title="Excluded" items={exclusionItems(routing.excluded, agents)} />
        <List title="Reasons" items={routing.reasons} />
      </dl>
    </details>
  );
}
