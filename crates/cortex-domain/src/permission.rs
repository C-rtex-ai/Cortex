//! Authorization at the Core boundary (Plan §24.8, ADR 0008): what a kind of
//! caller may ask the Core to do. The Application layer asks the
//! [`PermissionCheck`] port before it runs a use case on behalf of a surface,
//! so no surface decides anything itself. [`BasicPermissions`] is the whole
//! policy of V1.5 (a matrix of caller kind × class of action); the Permission
//! System of S23 replaces the implementation behind the same port.

use crate::agent::AgentRole;

/// A use case a surface can ask for. `as_str` is the name the use case runs
/// (and is logged) under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    ListProjects,
    ListAgents,
    GetAgent,
    ReadAgentEvents,
    CreateAgent,
    UpdateAgent,
    SendToAgent,
    StartAgent,
    StopAgent,
    InterruptAgent,
    ListRuntimes,
    ListTasks,
    GetTask,
    CreateObjective,
    CancelTask,
    CancelObjective,
    ListSkills,
    ApproveTask,
    RetryTask,
    PlanObjective,
    PostMessage,
    ReadMessages,
    AckMessage,
    IntegrateTask,
    ProposeObjective,
    ListProposals,
    EditProposal,
    ApproveProposal,
    RejectProposal,
    PauseObjective,
    ResumeObjective,
    ReassignTask,
    ListConversations,
    CreateConversation,
    GetCollaboration,
    SetCollaboration,
    ListPeers,
    DelegateTask,
    GetDelegation,
    /// The code graph of a project (WIT-58, ADR 0057).
    QueryCodeGraph,
    RefreshCodeGraph,
    /// Browser sessions of Obscura (WIT-59, ADR 0058).
    UseBrowser,
}

impl Action {
    pub const ALL: [Self; 42] = [
        Self::ListProjects,
        Self::ListAgents,
        Self::GetAgent,
        Self::ReadAgentEvents,
        Self::CreateAgent,
        Self::UpdateAgent,
        Self::SendToAgent,
        Self::StartAgent,
        Self::StopAgent,
        Self::InterruptAgent,
        Self::ListRuntimes,
        Self::ListTasks,
        Self::GetTask,
        Self::CreateObjective,
        Self::CancelTask,
        Self::CancelObjective,
        Self::ListSkills,
        Self::ApproveTask,
        Self::RetryTask,
        Self::PlanObjective,
        Self::PostMessage,
        Self::ReadMessages,
        Self::AckMessage,
        Self::IntegrateTask,
        Self::ProposeObjective,
        Self::ListProposals,
        Self::EditProposal,
        Self::ApproveProposal,
        Self::RejectProposal,
        Self::PauseObjective,
        Self::ResumeObjective,
        Self::ReassignTask,
        Self::ListConversations,
        Self::CreateConversation,
        Self::GetCollaboration,
        Self::SetCollaboration,
        Self::ListPeers,
        Self::DelegateTask,
        Self::GetDelegation,
        Self::QueryCodeGraph,
        Self::RefreshCodeGraph,
        Self::UseBrowser,
    ];

    /// The action named `name` (its `as_str`), if there is one.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == name)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ListProjects => "list_projects",
            Self::ListAgents => "list_agents",
            Self::GetAgent => "get_agent",
            Self::ReadAgentEvents => "agent_events",
            Self::CreateAgent => "create_agent",
            Self::UpdateAgent => "update_agent",
            Self::SendToAgent => "send_to_agent",
            Self::StartAgent => "start_agent",
            Self::StopAgent => "stop_agent",
            Self::InterruptAgent => "interrupt_agent",
            Self::ListRuntimes => "list_runtimes",
            Self::ListTasks => "list_tasks",
            Self::GetTask => "get_task",
            Self::CreateObjective => "create_objective",
            Self::CancelTask => "cancel_task",
            Self::CancelObjective => "cancel_objective",
            Self::ListSkills => "list_skills",
            Self::ApproveTask => "approve_task",
            Self::RetryTask => "retry_task",
            Self::PlanObjective => "plan_objective",
            Self::PostMessage => "post_message",
            Self::ReadMessages => "read_messages",
            Self::AckMessage => "ack_message",
            Self::IntegrateTask => "integrate_task",
            Self::ProposeObjective => "propose_objective",
            Self::ListProposals => "list_proposals",
            Self::EditProposal => "edit_proposal",
            Self::ApproveProposal => "approve_proposal",
            Self::RejectProposal => "reject_proposal",
            Self::PauseObjective => "pause_objective",
            Self::ResumeObjective => "resume_objective",
            Self::ReassignTask => "reassign_task",
            Self::ListConversations => "list_conversations",
            Self::CreateConversation => "create_conversation",
            Self::GetCollaboration => "get_collaboration",
            Self::SetCollaboration => "set_collaboration",
            Self::ListPeers => "list_peers",
            Self::DelegateTask => "delegate_task",
            Self::GetDelegation => "get_delegation",
            Self::QueryCodeGraph => "query_code_graph",
            Self::RefreshCodeGraph => "refresh_code_graph",
            Self::UseBrowser => "use_browser",
        }
    }

    pub fn class(self) -> ActionClass {
        match self {
            Self::ListProjects
            | Self::ListAgents
            | Self::GetAgent
            | Self::ReadAgentEvents
            | Self::ListRuntimes
            | Self::ListTasks
            | Self::GetTask
            | Self::ListSkills
            | Self::ReadMessages
            | Self::ListProposals
            | Self::ListConversations
            | Self::GetCollaboration
            | Self::ListPeers
            | Self::GetDelegation
            | Self::QueryCodeGraph => ActionClass::Read,
            // A new chat stores a record and reaches no runtime.
            Self::CreateConversation => ActionClass::Write,
            // Creating or reconfiguring an Agent is administrative; sending
            // reaches a runtime. An Objective's Tasks reach runtimes through
            // the dispatcher.
            Self::CreateAgent | Self::UpdateAgent | Self::SendToAgent | Self::CreateObjective => {
                ActionClass::Write
            }
            // Interrupting ends the runtime's current work (ADR 0009), and so
            // does cancelling a running Task (ADR 0011).
            Self::StartAgent
            | Self::StopAgent
            | Self::InterruptAgent
            | Self::CancelTask
            | Self::CancelObjective => ActionClass::Control,
            // A person's decision about a BLOCKED Task (ADR 0020): it completes
            // the Task or starts a runtime turn again. Agents and hooks never
            // take it (I17).
            Self::ApproveTask | Self::RetryTask => ActionClass::Control,
            // The planner (F14, ADR 0021) starts a runtime session; it stores
            // nothing, but each call spends a turn of the reference runtime.
            Self::PlanObjective => ActionClass::Control,
            // The Message Bus (S09, ADR 0025) stores a message or its ack and
            // reaches no runtime: the recipient reads it when it asks.
            Self::PostMessage | Self::AckMessage => ActionClass::Write,
            // A person brings a Task's worktree into the project folder (ADR
            // 0027): it changes what the user works on, so Agents and hooks
            // never take it.
            Self::IntegrateTask => ActionClass::Control,
            // Plan proposals (S14, ADR 0031). Proposing spends a turn of the
            // reference runtime like `plan_objective`. Approving is the one
            // decision that turns a planner's text into work: only a person
            // takes it, like `approve_task`. Editing and rejecting change
            // only the proposal records, but also belong to that person.
            Self::ProposeObjective | Self::ApproveProposal => ActionClass::Control,
            Self::EditProposal | Self::RejectProposal => ActionClass::Write,
            // Flow control (S15, ADR 0033). Pausing with `interrupt` ends
            // runtime turns like cancelling does, and resuming starts them
            // again; reassigning decides which Agent a Task reaches. Only a
            // person takes them; an Agent or a hook never does (I17).
            Self::PauseObjective | Self::ResumeObjective | Self::ReassignTask => {
                ActionClass::Control
            }
            // Collaboration (WIT-22, ADR 0037). Turning it on makes Agents
            // reach each other and delivers a skill to them: only a person
            // decides. Delegating stores an Objective of one Task that the
            // dispatcher hands to a runtime, like `create_objective`, but
            // an Agent may ask for it: the Application then checks that the
            // project collaborates, that the peer may take the Task and that
            // the chain of delegations stays short and acyclic.
            Self::SetCollaboration => ActionClass::Control,
            Self::DelegateTask => ActionClass::Write,
            // An update of the code graph runs Graphify on the project's
            // files and rewrites its graphify-out/ (WIT-58): Cortex starts it
            // when work ends, and a person may ask for one.
            Self::RefreshCodeGraph => ActionClass::Write,
            // A browser session is a process Cortex starts that reaches the
            // network (WIT-59): never while the Core drains, and only for
            // the orchestrator, which reads the web for its plan.
            Self::UseBrowser => ActionClass::Write,
        }
    }
}

/// What an action does to the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionClass {
    /// Changes nothing.
    Read,
    /// Creates or changes Cortex state, or delivers input to an Agent.
    Write,
    /// Starts or ends a runtime process.
    Control,
}

impl ActionClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Control => "control",
        }
    }
}

/// Who is asking, as far as authorization is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallerKind {
    /// The person who owns the Cortex installation.
    User,
    /// An Agent, through the credential of its Session.
    Agent,
    /// A hook the user configured (TODO 11.1), running one of its typed
    /// actions.
    Hook,
    /// An Agent with the Orchestrator role (ADR 0035), through the credential
    /// of its Session: it coordinates Workers and has no other power.
    Orchestrator,
}

impl CallerKind {
    /// The kind of an Agent caller with `role` (ADR 0035).
    pub fn for_agent(role: AgentRole) -> Self {
        match role {
            AgentRole::Worker => Self::Agent,
            AgentRole::Orchestrator => Self::Orchestrator,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::Hook => "hook",
            Self::Orchestrator => "orchestrator",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
}

/// The authorization port. A decision is a pure function of its inputs for
/// the implementation of V1.5; later ones may consult state, so `check` takes
/// `&self` and must not block.
pub trait PermissionCheck: Send + Sync {
    fn check(&self, caller: CallerKind, action: Action) -> Decision;
}

/// The policy of V1.5: the user may do everything; an Agent may read, use
/// the Message Bus (`post_message`, `ack_message`, ADR 0025) and delegate a
/// Task to a peer (`delegate_task`, ADR 0037), nothing else.
/// Agents are denied `send_to_agent` because a message from one Agent to
/// another would bypass the Message Bus (S9). A hook may read and do what its
/// typed actions need (`send_to_agent`, `create_objective`), never a control
/// action nor `create_agent` (TODO 11.4): it grants nothing on its own. An
/// Orchestrator (ADR 0035) may read, plan work as an Objective of Tasks
/// (ADR 0055), create and reconfigure Agents, start them and use the Message
/// Bus: the capabilities of coordinating, and no action that stops,
/// interrupts, feeds, spends a planner turn or decides what a person decides.
#[derive(Debug, Clone, Copy, Default)]
pub struct BasicPermissions;

/// What an Orchestrator may do besides reading.
const ORCHESTRATOR_ACTIONS: [Action; 7] = [
    Action::CreateObjective,
    Action::CreateAgent,
    Action::UpdateAgent,
    Action::StartAgent,
    Action::PostMessage,
    Action::AckMessage,
    Action::UseBrowser,
];

impl PermissionCheck for BasicPermissions {
    fn check(&self, caller: CallerKind, action: Action) -> Decision {
        match (caller, action.class()) {
            (CallerKind::User, _)
            | (
                CallerKind::Agent | CallerKind::Hook | CallerKind::Orchestrator,
                ActionClass::Read,
            ) => Decision::Allow,
            (CallerKind::Orchestrator, _) if ORCHESTRATOR_ACTIONS.contains(&action) => {
                Decision::Allow
            }
            (CallerKind::Orchestrator, _) => Decision::Deny,
            (CallerKind::Agent, _)
                if matches!(
                    action,
                    Action::PostMessage | Action::AckMessage | Action::DelegateTask
                ) =>
            {
                Decision::Allow
            }
            (CallerKind::Hook, _)
                if matches!(action, Action::SendToAgent | Action::CreateObjective) =>
            {
                Decision::Allow
            }
            (CallerKind::Agent | CallerKind::Hook, _) => Decision::Deny,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_named_after_their_use_cases_and_classified() {
        let expected = [
            (Action::ListProjects, "list_projects", ActionClass::Read),
            (Action::ListAgents, "list_agents", ActionClass::Read),
            (Action::GetAgent, "get_agent", ActionClass::Read),
            (Action::ReadAgentEvents, "agent_events", ActionClass::Read),
            (Action::CreateAgent, "create_agent", ActionClass::Write),
            (Action::UpdateAgent, "update_agent", ActionClass::Write),
            (Action::SendToAgent, "send_to_agent", ActionClass::Write),
            (Action::StartAgent, "start_agent", ActionClass::Control),
            (Action::StopAgent, "stop_agent", ActionClass::Control),
            (
                Action::InterruptAgent,
                "interrupt_agent",
                ActionClass::Control,
            ),
            (Action::ListRuntimes, "list_runtimes", ActionClass::Read),
            (Action::ListTasks, "list_tasks", ActionClass::Read),
            (Action::GetTask, "get_task", ActionClass::Read),
            (
                Action::CreateObjective,
                "create_objective",
                ActionClass::Write,
            ),
            (Action::CancelTask, "cancel_task", ActionClass::Control),
            (
                Action::CancelObjective,
                "cancel_objective",
                ActionClass::Control,
            ),
            (Action::ListSkills, "list_skills", ActionClass::Read),
            (Action::ApproveTask, "approve_task", ActionClass::Control),
            (Action::RetryTask, "retry_task", ActionClass::Control),
            (
                Action::PlanObjective,
                "plan_objective",
                ActionClass::Control,
            ),
            (Action::PostMessage, "post_message", ActionClass::Write),
            (Action::ReadMessages, "read_messages", ActionClass::Read),
            (Action::AckMessage, "ack_message", ActionClass::Write),
            (
                Action::IntegrateTask,
                "integrate_task",
                ActionClass::Control,
            ),
            (
                Action::ProposeObjective,
                "propose_objective",
                ActionClass::Control,
            ),
            (Action::ListProposals, "list_proposals", ActionClass::Read),
            (Action::EditProposal, "edit_proposal", ActionClass::Write),
            (
                Action::ApproveProposal,
                "approve_proposal",
                ActionClass::Control,
            ),
            (
                Action::RejectProposal,
                "reject_proposal",
                ActionClass::Write,
            ),
            (
                Action::PauseObjective,
                "pause_objective",
                ActionClass::Control,
            ),
            (
                Action::ResumeObjective,
                "resume_objective",
                ActionClass::Control,
            ),
            (Action::ReassignTask, "reassign_task", ActionClass::Control),
            (
                Action::ListConversations,
                "list_conversations",
                ActionClass::Read,
            ),
            (
                Action::CreateConversation,
                "create_conversation",
                ActionClass::Write,
            ),
            (
                Action::GetCollaboration,
                "get_collaboration",
                ActionClass::Read,
            ),
            (
                Action::SetCollaboration,
                "set_collaboration",
                ActionClass::Control,
            ),
            (Action::ListPeers, "list_peers", ActionClass::Read),
            (Action::DelegateTask, "delegate_task", ActionClass::Write),
            (Action::GetDelegation, "get_delegation", ActionClass::Read),
            (
                Action::QueryCodeGraph,
                "query_code_graph",
                ActionClass::Read,
            ),
            (
                Action::RefreshCodeGraph,
                "refresh_code_graph",
                ActionClass::Write,
            ),
            (Action::UseBrowser, "use_browser", ActionClass::Write),
        ];

        assert_eq!(expected.len(), Action::ALL.len());
        for (action, name, class) in expected {
            assert!(Action::ALL.contains(&action), "{action:?} is in ALL");
            assert_eq!(action.as_str(), name);
            assert_eq!(action.class(), class, "{name}");
            assert_eq!(Action::from_name(name), Some(action));
        }
        assert_eq!(Action::from_name("shell"), None);
    }

    #[test]
    fn the_user_may_do_everything() {
        for action in Action::ALL {
            assert_eq!(
                BasicPermissions.check(CallerKind::User, action),
                Decision::Allow,
                "{action:?}"
            );
        }
    }

    #[test]
    fn an_agent_may_only_read_use_the_message_bus_and_delegate() {
        for action in Action::ALL {
            let expected = match action.class() {
                ActionClass::Read => Decision::Allow,
                _ if matches!(
                    action,
                    Action::PostMessage | Action::AckMessage | Action::DelegateTask
                ) =>
                {
                    Decision::Allow
                }
                ActionClass::Write | ActionClass::Control => Decision::Deny,
            };
            assert_eq!(
                BasicPermissions.check(CallerKind::Agent, action),
                expected,
                "{action:?}"
            );
        }
        assert_eq!(
            BasicPermissions.check(CallerKind::Agent, Action::CreateAgent),
            Decision::Deny,
            "creating an Agent is administrative"
        );
        assert_eq!(
            BasicPermissions.check(CallerKind::Agent, Action::SendToAgent),
            Decision::Deny,
            "a message between Agents belongs to the Message Bus"
        );
        assert_eq!(
            BasicPermissions.check(CallerKind::Agent, Action::ListAgents),
            Decision::Allow
        );
        assert_eq!(
            BasicPermissions.check(CallerKind::Agent, Action::SetCollaboration),
            Decision::Deny,
            "turning collaboration on is a person's decision"
        );
        assert_eq!(
            BasicPermissions.check(CallerKind::Hook, Action::DelegateTask),
            Decision::Deny,
            "a hook has no peers to delegate to"
        );
    }

    /// ADR 0035 and ADR 0055: the Orchestrator's power is exactly reading,
    /// planning an Objective of Tasks, creating and reconfiguring Agents,
    /// starting them and the Message Bus.
    #[test]
    fn an_orchestrator_may_read_coordinate_agents_and_use_the_message_bus_and_nothing_else() {
        let allowed_writes = [
            Action::CreateObjective,
            Action::CreateAgent,
            Action::UpdateAgent,
            Action::StartAgent,
            Action::PostMessage,
            Action::AckMessage,
            Action::UseBrowser,
        ];
        for action in Action::ALL {
            let expected =
                if action.class() == ActionClass::Read || allowed_writes.contains(&action) {
                    Decision::Allow
                } else {
                    Decision::Deny
                };
            assert_eq!(
                BasicPermissions.check(CallerKind::Orchestrator, action),
                expected,
                "{action:?}"
            );
        }
        // Naming what must stay out of reach, so widening the allow-list above
        // cannot go unnoticed: nothing that ends a runtime, feeds an Agent
        // directly, spends a planner turn, or decides what a person decides.
        for denied in [
            Action::StopAgent,
            Action::InterruptAgent,
            Action::SendToAgent,
            Action::CancelTask,
            Action::CancelObjective,
            Action::ApproveTask,
            Action::RetryTask,
            Action::PlanObjective,
            Action::ProposeObjective,
            Action::ApproveProposal,
            Action::IntegrateTask,
            Action::PauseObjective,
            Action::ResumeObjective,
            Action::ReassignTask,
            Action::EditProposal,
            Action::RejectProposal,
        ] {
            assert_eq!(
                BasicPermissions.check(CallerKind::Orchestrator, denied),
                Decision::Deny,
                "{denied:?}"
            );
        }
    }

    #[test]
    fn an_agent_caller_is_an_orchestrator_exactly_when_its_role_says_so() {
        assert_eq!(CallerKind::for_agent(AgentRole::Worker), CallerKind::Agent);
        assert_eq!(
            CallerKind::for_agent(AgentRole::Orchestrator),
            CallerKind::Orchestrator
        );
        assert_eq!(CallerKind::Orchestrator.as_str(), "orchestrator");
    }

    #[test]
    fn a_worker_agent_still_cannot_create_or_reconfigure_agents() {
        for action in [Action::CreateAgent, Action::UpdateAgent, Action::StartAgent] {
            assert_eq!(
                BasicPermissions.check(CallerKind::Agent, action),
                Decision::Deny,
                "{action:?}"
            );
            assert_eq!(
                BasicPermissions.check(CallerKind::Hook, action),
                Decision::Deny,
                "{action:?}"
            );
        }
    }

    #[test]
    fn a_hook_may_read_and_do_only_what_its_actions_need() {
        for action in Action::ALL {
            let expected = match action {
                Action::SendToAgent | Action::CreateObjective => Decision::Allow,
                _ if action.class() == ActionClass::Read => Decision::Allow,
                _ => Decision::Deny,
            };
            assert_eq!(
                BasicPermissions.check(CallerKind::Hook, action),
                expected,
                "{action:?}"
            );
        }
        for denied in [
            Action::CreateAgent,
            Action::StartAgent,
            Action::StopAgent,
            Action::InterruptAgent,
            Action::CancelTask,
            Action::ApproveTask,
            Action::RetryTask,
            Action::CancelObjective,
            Action::PlanObjective,
            Action::IntegrateTask,
            Action::ProposeObjective,
            Action::EditProposal,
            Action::ApproveProposal,
            Action::RejectProposal,
        ] {
            assert_eq!(
                BasicPermissions.check(CallerKind::Hook, denied),
                Decision::Deny,
                "a hook never controls a process nor creates an Agent: {denied:?}"
            );
        }
    }
}
