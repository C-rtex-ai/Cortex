//! The main group through the real Core components, the bus's log in memory.

use std::collections::BTreeMap;

use cortex_domain::hook::HookOrigin;
use cortex_domain::ids::{ProjectId, SessionId};
use cortex_domain::message::Posted;

use super::*;
use crate::fixture::{Fixture, TURN_RUNTIME};
use crate::{CreateAgentRequest, InteractionMode, Origin, PostMessageRequest, ReadMessagesRequest};

fn as_agent(agent: &Agent) -> CallContext {
    CallContext::new(
        Origin::Mcp,
        Caller::Agent {
            agent_id: agent.agent_id().clone(),
            session_id: SessionId::from_string(format!("{}-session", agent.agent_id())),
        },
    )
}

fn user() -> CallContext {
    CallContext::new(Origin::Desktop, Caller::User)
}

fn named(fixture: &Fixture, name: &str) -> Agent {
    fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: fixture.project().project_id().clone(),
            runtime_id: TURN_RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap()
}

/// The group notices waiting for `agent`, by post sequence.
fn notices(fixture: &Fixture, agent: &Agent) -> Vec<String> {
    fixture
        .api
        .read_messages_as(&as_agent(agent), ReadMessagesRequest::default())
        .unwrap()
        .messages
        .iter()
        .filter(|message| message.sender() == &Sender::Core)
        .map(|message| message.body().lines().next().unwrap_or_default().to_owned())
        .collect()
}

/// The group notices waiting for `agent`: whole body and kind.
fn bodies(fixture: &Fixture, agent: &Agent) -> Vec<(String, MessageKind)> {
    fixture
        .api
        .read_messages_as(&as_agent(agent), ReadMessagesRequest::default())
        .unwrap()
        .messages
        .iter()
        .filter(|message| message.sender() == &Sender::Core)
        .map(|message| (message.body().to_owned(), message.kind()))
        .collect()
}

fn history(fixture: &Fixture) -> Vec<(String, String)> {
    fixture
        .api
        .read_group_as(&user(), None, None)
        .unwrap()
        .posts
        .into_iter()
        .map(|post| (post.author_name, post.text))
        .collect()
}

#[test]
fn a_post_of_the_user_reaches_every_running_agent_and_asks_those_it_mentions() {
    let fixture = Fixture::new();
    let dev = named(&fixture, "Dev");
    let reviewer = named(&fixture, "Reviewer");
    let idle = named(&fixture, "Idle");
    fixture.api.start_agent(dev.agent_id()).unwrap();
    fixture.api.start_agent(reviewer.agent_id()).unwrap();

    let first = fixture
        .api
        .post_to_group_as(
            &user(),
            "Who can look at the login bug?".to_owned(),
            Vec::new(),
            None,
        )
        .unwrap();
    assert_eq!(first.author, Author::User);
    assert_eq!(first.author_name, "User");
    assert_eq!(
        notices(&fixture, &dev),
        ["Main group, post #1. User wrote:"]
    );
    assert_eq!(
        notices(&fixture, &reviewer),
        ["Main group, post #1. User wrote:"]
    );
    assert!(
        notices(&fixture, &idle).is_empty(),
        "a stopped agent reads the history later"
    );

    let second = fixture
        .api
        .post_to_group_as(
            &user(),
            "@reviewer please check the diff".to_owned(),
            Vec::new(),
            None,
        )
        .unwrap();
    assert_eq!(second.mentions, vec![reviewer.agent_id().clone()]);
    // Everyone running is told; only the one it mentions is asked to answer.
    assert_eq!(notices(&fixture, &dev).len(), 2);
    assert_eq!(notices(&fixture, &reviewer).len(), 2);
    let told = &bodies(&fixture, &dev)[1];
    assert!(
        told.1 == MessageKind::Request && told.0.contains("only if it concerns you"),
        "{told:?}"
    );
    let asked = &bodies(&fixture, &reviewer)[1];
    assert!(
        asked.1 == MessageKind::Request && asked.0.contains("It mentions you"),
        "{asked:?}"
    );
    assert_eq!(
        fixture
            .bus
            .published()
            .iter()
            .filter(|event| event.event_type == event_types::GROUP_POSTED)
            .count(),
        2
    );
}

#[test]
fn a_post_of_an_agent_wakes_only_the_agents_it_mentions_and_reaches_the_others_quietly() {
    let fixture = Fixture::new();
    let dev = named(&fixture, "Dev");
    let reviewer = named(&fixture, "Reviewer");
    fixture.api.start_agent(dev.agent_id()).unwrap();
    fixture.api.start_agent(reviewer.agent_id()).unwrap();

    fixture
        .api
        .post_to_group_as(
            &as_agent(&dev),
            "I found the cause: a stale token.".to_owned(),
            Vec::new(),
            None,
        )
        .unwrap();
    // Seen by the reviewer, but as a quiet status: it waits for its next turn.
    let quiet = bodies(&fixture, &reviewer);
    assert_eq!(quiet.len(), 1);
    assert_eq!(quiet[0].1, MessageKind::Status);
    assert!(quiet[0].0.contains("no answer is expected"), "{quiet:?}");

    fixture
        .api
        .post_to_group_as(
            &as_agent(&dev),
            "@Reviewer and @Dev: can you confirm?".to_owned(),
            Vec::new(),
            None,
        )
        .unwrap();
    assert_eq!(
        notices(&fixture, &reviewer),
        [
            "Main group, post #1. Dev wrote:",
            "Main group, post #2. Dev wrote:"
        ]
    );
    assert_eq!(bodies(&fixture, &reviewer)[1].1, MessageKind::Request);
    assert!(
        notices(&fixture, &dev).is_empty(),
        "an agent is never told of its own post"
    );
    assert_eq!(
        history(&fixture),
        [
            (
                "Dev".to_owned(),
                "I found the cause: a stale token.".to_owned()
            ),
            (
                "Dev".to_owned(),
                "@Reviewer and @Dev: can you confirm?".to_owned()
            ),
        ]
    );
    let after = fixture
        .api
        .read_group_as(&as_agent(&reviewer), Some(1), None)
        .unwrap();
    assert_eq!(after.posts.len(), 1);
    assert_eq!(after.posts[0].sequence, 2);
}

#[test]
fn a_direct_message_between_agents_shows_in_the_history() {
    let fixture = Fixture::new();
    let dev = named(&fixture, "Dev");
    let reviewer = named(&fixture, "Reviewer");
    let project_id: ProjectId = fixture.project().project_id().clone();

    let posted = fixture
        .api
        .post_message_as(
            &as_agent(&dev),
            PostMessageRequest {
                project_id,
                objective_id: None,
                recipient: Recipient::Agent {
                    agent_id: reviewer.agent_id().clone(),
                },
                kind: MessageKind::Request,
                topic: Default::default(),
                task_id: None,
                action: None,
                body: "Can you run the tests?".to_owned(),
                reply_to: None,
                dedupe_key: None,
                ttl_seconds: None,
            },
        )
        .unwrap();
    assert!(matches!(posted, Posted::Sent(_)));

    let read = fixture.api.read_group_as(&user(), None, None).unwrap();
    assert_eq!(read.posts.len(), 1);
    let post = &read.posts[0];
    assert_eq!(post.author_name, "Dev");
    assert_eq!(post.to.as_ref(), Some(reviewer.agent_id()));
    assert_eq!(post.to_name.as_deref(), Some("Reviewer"));
    assert_eq!(post.text, "Can you run the tests?");
}

#[test]
fn a_hook_has_no_voice_in_the_group() {
    let fixture = Fixture::new();
    let hook = CallContext::new(
        Origin::Mcp,
        Caller::Hook {
            origin: HookOrigin::new(vec!["h".to_owned()]),
        },
    );
    assert!(
        fixture
            .api
            .post_to_group_as(&hook, "hi".to_owned(), Vec::new(), None)
            .is_err()
    );
    assert!(fixture.api.read_group_as(&hook, None, None).is_err());
    assert!(
        fixture
            .api
            .post_to_group_as(&user(), "   ".to_owned(), Vec::new(), None)
            .is_err()
    );
    assert!(history(&fixture).is_empty());
}

#[test]
fn a_post_points_at_files_and_tasks_that_exist_and_the_agents_are_told_what_they_are() {
    let fixture = Fixture::new();
    let dev = named(&fixture, "Dev");
    fixture.api.start_agent(dev.agent_id()).unwrap();
    let project = fixture.project();
    fixture
        .project_scanner
        .set_files(project.root_path(), &["src/login.rs", "README.md"]);
    let objective = fixture
        .api
        .create_objective(crate::CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Fix login".to_owned(),
            tasks: vec![crate::CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Find the stale token".to_owned(),
                description: "Look at the session cache.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: None,
            }],
        })
        .unwrap();
    let task_id = objective.tasks[0].task.task_id().clone();
    let file = Reference::File {
        project_id: project.project_id().clone(),
        path: "src/login.rs".to_owned(),
    };
    let task = Reference::Task {
        task_id: task_id.clone(),
    };

    let posted = fixture
        .api
        .post_to_group_as(
            &user(),
            "Look at this".to_owned(),
            vec![file.clone(), task.clone()],
            None,
        )
        .unwrap();
    assert_eq!(posted.references.len(), 2);
    assert_eq!(posted.references[0].label, "src/login.rs");
    assert_eq!(posted.references[1].label, "Find the stale token");
    assert!(!posted.references[1].missing);

    let body = fixture
        .api
        .read_messages_as(&as_agent(&dev), ReadMessagesRequest::default())
        .unwrap()
        .messages
        .iter()
        .find(|message| message.sender() == &Sender::Core)
        .map(|message| message.body().to_owned())
        .unwrap();
    let path = project.root_path().join("src/login.rs");
    assert!(body.contains(&path.display().to_string()), "{body}");
    assert!(
        body.contains(task_id.as_str()) && body.contains("Find the stale token"),
        "{body}"
    );

    // A file that is not in the project, or a Task that does not exist, refuses the post.
    let missing = Reference::File {
        project_id: project.project_id().clone(),
        path: "src/gone.rs".to_owned(),
    };
    let refused = fixture
        .api
        .post_to_group_as(&user(), "and this".to_owned(), vec![missing], None)
        .unwrap_err();
    assert_eq!(refused.code(), "reference.file_not_found");
    let ghost = Reference::Task {
        task_id: cortex_domain::ids::TaskId::from_string("nope"),
    };
    assert!(
        fixture
            .api
            .post_to_group_as(&user(), "and this".to_owned(), vec![ghost], None)
            .is_err()
    );
    assert_eq!(history(&fixture).len(), 1);

    // The read shows them too, and the search finds the file.
    let read = fixture.api.read_group_as(&user(), None, None).unwrap();
    assert_eq!(read.posts[0].references[0].detail, project.name().as_str());
    let found = fixture.api.search_project_files("log", None).unwrap();
    assert_eq!(
        found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        vec!["src/login.rs"]
    );
}

#[test]
fn a_post_keeps_the_voice_clip_it_was_recorded_from_and_a_forged_clip_is_refused() {
    let fixture = Fixture::new();
    let clip = VoiceClip {
        id: "0123456789abcdef0123456789abcdef".to_owned(),
        duration_ms: 4_200,
    };

    let posted = fixture
        .api
        .post_to_group_as(&user(), "Look at the login bug".to_owned(), Vec::new(), Some(clip.clone()))
        .unwrap();

    assert_eq!(posted.voice.as_ref(), Some(&clip));
    let read = fixture.api.read_group_as(&user(), None, None).unwrap();
    assert_eq!(read.posts[0].voice.as_ref(), Some(&clip));
    let forged = VoiceClip {
        id: "../../secrets".to_owned(),
        duration_ms: 10,
    };
    let refused = fixture
        .api
        .post_to_group_as(&user(), "again".to_owned(), Vec::new(), Some(forged))
        .unwrap_err();
    assert_eq!(refused.code(), "voice.invalid_clip");
    assert_eq!(history(&fixture).len(), 1);
}
