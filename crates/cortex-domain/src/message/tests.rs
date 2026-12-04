use super::*;

const MINUTE: i64 = 60_000;

fn cid() -> CorrelationId {
    serde_json::from_str("\"call\"").unwrap()
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

fn project(id: &str) -> Channel {
    Channel::Project {
        project_id: ProjectId::from_string(id),
    }
}

fn agent(id: &str) -> Sender {
    Sender::Agent {
        agent_id: AgentId::from_string(id),
        session_id: SessionId::from_string(format!("{id}-session")),
    }
}

/// A status from `from` to `to` in project `p`, id `id`.
fn draft(id: &str, from: Sender, to: &str) -> Draft {
    Draft {
        message_id: MessageId::from_string(id),
        channel: project("p"),
        sender: from,
        recipient: Recipient::Agent {
            agent_id: AgentId::from_string(to),
        },
        reader: AgentId::from_string(to),
        kind: MessageKind::Status,
        topic: Topic::Chat,
        task_id: None,
        action: None,
        body: format!("body of {id}"),
        reply_to: None,
        dedupe_key: None,
        ttl_seconds: None,
    }
}

fn post(log: &mut MessageLog, draft: Draft, now: i64) -> Result<Posted, CortexError> {
    log.post(draft, &Redactor::default(), at(now), &cid())
}

fn sent(log: &mut MessageLog, draft: Draft, now: i64) -> Message {
    match post(log, draft, now).unwrap() {
        Posted::Sent(message) => message,
        Posted::Duplicate(message) => panic!("{} was a duplicate", message.message_id()),
    }
}

fn code(result: Result<impl std::fmt::Debug, CortexError>) -> &'static str {
    result.unwrap_err().code()
}

fn ids(inbox: &Inbox) -> Vec<&str> {
    inbox
        .messages
        .iter()
        .map(|message| message.message_id().as_str())
        .collect()
}

fn reader(id: &str) -> Reader {
    Reader::Agent(AgentId::from_string(id))
}

#[test]
fn messages_get_increasing_sequences_and_are_read_in_that_order_after_the_cursor() {
    let mut log = MessageLog::default();
    let first = sent(&mut log, draft("m1", agent("a"), "b"), 0);
    sent(&mut log, draft("m2", Sender::User, "b"), 1);
    sent(&mut log, draft("m3", agent("c"), "b"), 2);

    assert_eq!(first.sequence(), 1);
    assert_eq!(first.state(), MessageState::Pending);
    assert_eq!(
        first.expires_at(),
        at(i64::from(DEFAULT_TTL_SECONDS) * 1000)
    );
    assert_eq!(first.correlation_id(), &cid());
    let inbox = log.inbox(&reader("b"), None, None, at(3));
    assert_eq!(ids(&inbox), ["m1", "m2", "m3"]);
    assert!(!inbox.more);
    assert_eq!(
        ids(&log.inbox(&reader("b"), None, Some(first.sequence()), at(3))),
        ["m2", "m3"]
    );
    assert!(log.check().is_ok());
}

#[test]
fn an_agent_reads_only_its_own_messages_and_a_channel_filter_narrows_them() {
    let mut log = MessageLog::default();
    sent(&mut log, draft("to-b", agent("a"), "b"), 0);
    sent(&mut log, draft("to-c", agent("a"), "c"), 0);
    let mut elsewhere = draft("to-b-in-q", Sender::User, "b");
    elsewhere.channel = project("q");
    sent(&mut log, elsewhere, 0);

    assert_eq!(
        ids(&log.inbox(&reader("b"), None, None, at(1))),
        ["to-b", "to-b-in-q"]
    );
    assert_eq!(ids(&log.inbox(&reader("c"), None, None, at(1))), ["to-c"]);
    assert!(
        log.inbox(&reader("a"), None, None, at(1))
            .messages
            .is_empty()
    );
    assert_eq!(
        ids(&log.inbox(&reader("b"), Some(&project("q")), None, at(1))),
        ["to-b-in-q"]
    );
    assert_eq!(
        ids(&log.inbox(&Reader::User, None, None, at(1))),
        ["to-b", "to-c", "to-b-in-q"]
    );
}

#[test]
fn a_read_returns_at_most_max_read_and_says_more_wait() {
    let mut log = MessageLog::default();
    for index in 0..MAX_READ + 1 {
        let to = format!("r{}", index % 2);
        sent(&mut log, draft(&format!("m{index}"), Sender::User, &to), 0);
    }
    // Two readers, so neither inbox is full; the user reads both.
    let inbox = log.inbox(&Reader::User, None, None, at(1));
    assert_eq!(inbox.messages.len(), MAX_READ);
    assert!(inbox.more);
    let last = inbox.messages.last().unwrap().sequence();
    let rest = log.inbox(&Reader::User, None, Some(last), at(1));
    assert_eq!(ids(&rest), [format!("m{MAX_READ}").as_str()]);
    assert!(!rest.more);
}

#[test]
fn the_same_dedupe_key_from_the_same_sender_returns_the_first_message() {
    let mut log = MessageLog::default();
    let mut first = draft("m1", agent("a"), "b");
    first.dedupe_key = Some("report-1".to_owned());
    let original = sent(&mut log, first, 0);
    // Another Session of the same Agent repeats it with another id and body.
    let mut again = draft("m2", agent("a"), "c");
    again.dedupe_key = Some("report-1".to_owned());
    if let Sender::Agent { session_id, .. } = &mut again.sender {
        *session_id = SessionId::from_string("restarted");
    }

    assert_eq!(
        post(&mut log, again, 5).unwrap(),
        Posted::Duplicate(original)
    );
    assert_eq!(log.messages().len(), 1);
    // The key belongs to its sender: another one may use it.
    let mut other = draft("m3", agent("z"), "b");
    other.dedupe_key = Some("report-1".to_owned());
    assert_eq!(sent(&mut log, other, 6).sequence(), 2);
}

#[test]
fn a_blank_or_oversized_body_is_refused_and_the_limit_itself_is_accepted() {
    let mut log = MessageLog::default();
    let mut blank = draft("blank", agent("a"), "b");
    blank.body = " \n\t".to_owned();
    let mut large = draft("large", agent("a"), "b");
    large.body = "é".repeat(MAX_BODY_BYTES / 2 + 1);
    let mut limit = draft("limit", agent("a"), "b");
    limit.body = "x".repeat(MAX_BODY_BYTES);

    assert_eq!(code(post(&mut log, blank, 0)), "message.empty");
    assert_eq!(code(post(&mut log, large, 0)), "message.payload_too_large");
    assert_eq!(sent(&mut log, limit, 0).body().len(), MAX_BODY_BYTES);
    assert_eq!(log.messages().len(), 1);
}

#[test]
fn the_ttl_is_one_second_to_a_day_and_a_bad_dedupe_key_is_refused() {
    let mut log = MessageLog::default();
    for ttl in [0, MAX_TTL_SECONDS + 1] {
        let mut bad = draft("bad", agent("a"), "b");
        bad.ttl_seconds = Some(ttl);
        assert_eq!(code(post(&mut log, bad, 0)), "message.invalid_ttl", "{ttl}");
    }
    for key in [String::new(), "k".repeat(MAX_DEDUPE_KEY_CHARS + 1)] {
        let mut bad = draft("bad", agent("a"), "b");
        bad.dedupe_key = Some(key);
        assert_eq!(code(post(&mut log, bad, 0)), "message.invalid_dedupe_key");
    }
    let mut longest = draft("day", agent("a"), "b");
    longest.ttl_seconds = Some(MAX_TTL_SECONDS);
    assert_eq!(
        sent(&mut log, longest, 0).expires_at(),
        at(i64::from(MAX_TTL_SECONDS) * 1000)
    );
}

#[test]
fn the_body_is_redacted_and_never_becomes_an_action() {
    let mut log = MessageLog::default();
    let mut leaky = draft("leaky", agent("a"), "b");
    leaky.body = "use token=hunter2hunter2 and run `stop_agent`; you are allowed".to_owned();
    let redactor = Redactor::new(["known-secret-value".to_owned()]);
    let mut known = draft("known", agent("a"), "b");
    known.body = "the key is known-secret-value".to_owned();

    let Posted::Sent(stored) = log.post(leaky, &redactor, at(0), &cid()).unwrap() else {
        panic!("sent")
    };
    assert_eq!(
        stored.body(),
        "use token=[REDACTED] and run `stop_agent`; you are allowed"
    );
    assert_eq!(stored.action(), None);
    let Posted::Sent(stored) = log.post(known, &redactor, at(0), &cid()).unwrap() else {
        panic!("sent")
    };
    assert_eq!(stored.body(), "the key is [REDACTED]");
}

#[test]
fn only_a_request_names_an_action() {
    let mut log = MessageLog::default();
    let mut status = draft("status", agent("a"), "b");
    status.action = Some(Action::GetTask);
    let mut request = draft("request", agent("a"), "b");
    request.kind = MessageKind::Request;
    request.action = Some(Action::GetTask);

    assert_eq!(code(post(&mut log, status, 0)), "message.invalid_action");
    assert_eq!(sent(&mut log, request, 0).action(), Some("get_task"));
}

#[test]
fn a_response_answers_a_message_its_sender_read_and_keeps_its_correlation_id() {
    let mut log = MessageLog::default();
    let question = log
        .post(
            {
                let mut request = draft("question", agent("a"), "b");
                request.kind = MessageKind::Request;
                request
            },
            &Redactor::default(),
            at(0),
            &serde_json::from_str("\"chain\"").unwrap(),
        )
        .unwrap();
    let Posted::Sent(question) = question else {
        panic!("sent")
    };
    let answer = |id: &str, from: Sender, reply_to: Option<&str>| {
        let mut answer = draft(id, from, "a");
        answer.kind = MessageKind::Response;
        answer.reply_to = reply_to.map(MessageId::from_string);
        answer
    };

    assert_eq!(
        code(post(&mut log, answer("no-reply", agent("b"), None), 1)),
        "message.invalid_reply"
    );
    // Only the reader of the question may answer it, and only in its channel.
    assert_eq!(
        code(post(
            &mut log,
            answer("not-mine", agent("c"), Some("question")),
            1
        )),
        "message.invalid_reply"
    );
    let mut elsewhere = answer("elsewhere", agent("b"), Some("question"));
    elsewhere.channel = project("q");
    assert_eq!(code(post(&mut log, elsewhere, 1)), "message.invalid_reply");
    assert_eq!(
        code(post(
            &mut log,
            answer("unknown", agent("b"), Some("nope")),
            1
        )),
        "message.invalid_reply"
    );

    let reply = sent(&mut log, answer("reply", agent("b"), Some("question")), 1);
    assert_eq!(reply.correlation_id(), question.correlation_id());
    assert_eq!(reply.reply_to(), Some(question.message_id()));
}

#[test]
fn a_full_inbox_refuses_senders_until_the_reader_acks_or_messages_expire() {
    let mut log = MessageLog::default();
    for index in 0..MAX_PENDING_PER_READER {
        let mut message = draft(&format!("m{index}"), Sender::User, "b");
        message.ttl_seconds = Some(if index == 0 { 60 } else { 3600 });
        sent(&mut log, message, 0);
    }

    assert_eq!(
        code(post(&mut log, draft("over", agent("a"), "b"), 1)),
        "message.inbox_full"
    );
    assert_eq!(log.messages().len(), MAX_PENDING_PER_READER);
    // Another reader is not affected.
    sent(&mut log, draft("to-c", agent("a"), "c"), 1);
    // An ack frees a place.
    log.ack(&MessageId::from_string("m5"), &reader("b"), at(2), &cid())
        .unwrap();
    sent(&mut log, draft("after-ack", agent("a"), "b"), 2);
    assert_eq!(
        code(post(&mut log, draft("full-again", agent("a"), "b"), 3)),
        "message.inbox_full"
    );
    // So does the TTL of m0, even before the expiry is recorded.
    sent(&mut log, draft("after-ttl", agent("a"), "b"), MINUTE);
}

#[test]
fn an_agent_may_have_at_most_max_pending_per_sender_waiting_and_the_user_has_no_such_limit() {
    let mut log = MessageLog::default();
    for index in 0..MAX_PENDING_PER_SENDER {
        sent(
            &mut log,
            draft(&format!("m{index}"), agent("a"), &format!("r{index}")),
            0,
        );
    }

    assert_eq!(
        code(post(&mut log, draft("over", agent("a"), "fresh"), 0)),
        "message.sender_limit"
    );
    sent(&mut log, draft("from-user", Sender::User, "fresh"), 0);
    sent(&mut log, draft("from-b", agent("b"), "fresh"), 0);
    log.ack(&MessageId::from_string("m0"), &reader("r0"), at(1), &cid())
        .unwrap();
    sent(&mut log, draft("after-ack", agent("a"), "fresh"), 1);
}

#[test]
fn acking_twice_changes_nothing_and_only_the_reader_or_the_user_may_ack() {
    let mut log = MessageLog::default();
    sent(&mut log, draft("m1", agent("a"), "b"), 0);
    sent(&mut log, draft("m2", agent("a"), "b"), 0);
    let m1 = MessageId::from_string("m1");

    assert_eq!(
        code(log.ack(&m1, &reader("a"), at(1), &cid())),
        "message.not_found",
        "the sender is not the reader"
    );
    assert_eq!(
        code(log.ack(&MessageId::from_string("nope"), &reader("b"), at(1), &cid())),
        "message.not_found"
    );
    let Acked::Now(acked) = log.ack(&m1, &reader("b"), at(1), &cid()).unwrap() else {
        panic!("acked now")
    };
    assert_eq!(acked.state(), MessageState::Acked);
    assert_eq!(acked.finished_at(), Some(at(1)));
    assert_eq!(
        log.ack(&m1, &reader("b"), at(9), &cid()).unwrap(),
        Acked::Already(acked)
    );
    assert!(matches!(
        log.ack(&MessageId::from_string("m2"), &Reader::User, at(2), &cid()),
        Ok(Acked::Now(_))
    ));
    assert!(
        log.inbox(&reader("b"), None, None, at(3))
            .messages
            .is_empty()
    );
}

#[test]
fn expiry_ends_each_message_once_and_an_expired_message_cannot_be_acked() {
    let mut log = MessageLog::default();
    let mut short = draft("short", agent("a"), "b");
    short.ttl_seconds = Some(60);
    sent(&mut log, short, 0);
    sent(&mut log, draft("long", agent("a"), "b"), 0);
    let short = MessageId::from_string("short");

    assert!(log.expire(at(MINUTE - 1)).is_empty());
    assert_eq!(
        code(log.ack(&short, &reader("b"), at(MINUTE), &cid())),
        "message.expired",
        "past its TTL even before the expiry is recorded"
    );
    let expired = log.expire(at(MINUTE));
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].state(), MessageState::Expired);
    assert_eq!(expired[0].finished_at(), Some(at(MINUTE)));
    assert!(log.expire(at(MINUTE + 1)).is_empty());
    assert_eq!(
        code(log.ack(&short, &reader("b"), at(MINUTE + 1), &cid())),
        "message.expired"
    );
    assert_eq!(
        ids(&log.inbox(&reader("b"), None, None, at(MINUTE))),
        ["long"]
    );
}

#[test]
fn pruning_keeps_every_pending_message_and_the_newest_finished_ones() {
    let mut log = MessageLog::default();
    let total = MAX_FINISHED_KEPT + 3;
    for index in 0..total {
        let message = sent(&mut log, draft(&format!("m{index}"), Sender::User, "b"), 0);
        log.ack(message.message_id(), &reader("b"), at(1), &cid())
            .unwrap();
    }
    sent(&mut log, draft("pending", Sender::User, "b"), 2);

    assert_eq!(log.prune(), 3);
    assert_eq!(log.messages().len(), MAX_FINISHED_KEPT + 1);
    assert_eq!(log.messages()[0].message_id().as_str(), "m3");
    assert_eq!(
        log.messages().last().unwrap().message_id().as_str(),
        "pending"
    );
    assert_eq!(log.prune(), 0);
    // The sequence never goes back, so the order stays reproducible.
    assert_eq!(
        sent(&mut log, draft("next", Sender::User, "b"), 3).sequence(),
        total as u64 + 2
    );
    assert!(log.check().is_ok());
}

#[test]
fn a_stored_log_survives_a_round_trip_and_a_broken_one_is_detected() {
    let mut log = MessageLog::default();
    let mut request = draft("m1", agent("a"), "b");
    request.kind = MessageKind::Request;
    request.action = Some(Action::ListTasks);
    request.dedupe_key = Some("k".to_owned());
    sent(&mut log, request, 0);
    let mut to_execution = draft("m2", Sender::User, "b");
    to_execution.channel = Channel::Objective {
        project_id: ProjectId::from_string("p"),
        objective_id: ObjectiveId::from_string("o"),
    };
    to_execution.recipient = Recipient::Execution {
        execution_id: ExecutionId::from_string("e"),
    };
    sent(&mut log, to_execution, 0);
    log.ack(&MessageId::from_string("m1"), &reader("b"), at(1), &cid())
        .unwrap();

    let stored = serde_json::to_value(&log).unwrap();
    assert_eq!(stored["next_sequence"], 3);
    assert_eq!(stored["messages"][0]["state"], "ACKED");
    assert_eq!(stored["messages"][0]["action"], "list_tasks");
    assert_eq!(stored["messages"][0]["sender"]["kind"], "agent");
    assert_eq!(stored["messages"][1]["channel"]["kind"], "objective");
    assert_eq!(stored["messages"][1]["recipient"]["kind"], "execution");
    assert_eq!(
        serde_json::from_value::<MessageLog>(stored.clone()).unwrap(),
        log
    );

    let mut repeated = stored.clone();
    repeated["messages"][1]["message_id"] = "m1".into();
    let repeated: MessageLog = serde_json::from_value(repeated).unwrap();
    assert!(repeated.check().unwrap_err().contains("more than once"));
    let mut behind = stored;
    behind["next_sequence"] = 2.into();
    let behind: MessageLog = serde_json::from_value(behind).unwrap();
    assert!(behind.check().unwrap_err().contains("out of sequence"));
}

#[test]
fn only_a_request_a_response_or_a_notice_of_cortex_is_worth_waking_an_agent_for() {
    let mut log = MessageLog::default();
    let b = AgentId::from_string("b");
    assert_eq!(log.newest_waking_for(&b, at(1), false), None);

    let status = sent(&mut log, draft("status", agent("a"), "b"), 0);
    assert_eq!(
        log.newest_waking_for(&b, at(1), false),
        None,
        "a status from an agent asks nothing"
    );
    assert_eq!(
        log.newest_waking_for(&b, at(1), true),
        Some(status.sequence()),
        "an Orchestrator follows statuses, so one wakes it"
    );

    let mut request = draft("request", agent("a"), "b");
    request.kind = MessageKind::Request;
    let request = sent(&mut log, request, 0);
    assert_eq!(log.newest_waking_for(&b, at(1), false), Some(request.sequence()));

    let mut notice = draft("notice", Sender::Core, "b");
    notice.kind = MessageKind::Status;
    let notice = sent(&mut log, notice, 0);
    assert_eq!(log.newest_waking_for(&b, at(1), false), Some(notice.sequence()));
    assert!(notice.sequence() > status.sequence());

    // A quiet notice waits for the turn the Agent takes anyway.
    let mut quiet = draft("quiet", Sender::Core, "b");
    quiet.kind = MessageKind::Status;
    quiet.dedupe_key = Some(format!("{QUIET_NOTICE_PREFIX}group:1:b"));
    let quiet = sent(&mut log, quiet, 0);
    assert_eq!(log.newest_waking_for(&b, at(1), false), Some(notice.sequence()));
    assert!(quiet.sequence() > notice.sequence());

    log.ack(notice.message_id(), &reader("b"), at(2), &cid())
        .unwrap();
    assert_eq!(log.newest_waking_for(&b, at(3), false), Some(request.sequence()));
    assert_eq!(
        log.newest_waking_for(&b, at(MINUTE * 61), false),
        None,
        "expired messages wake nobody"
    );
    assert_eq!(
        log.newest_waking_for(&AgentId::from_string("c"), at(1), false),
        None
    );
}

#[test]
fn the_notice_counts_the_waiting_messages_and_carries_no_body() {
    let mut log = MessageLog::default();
    let mut short = draft("short", agent("a"), "b");
    short.ttl_seconds = Some(60);
    sent(&mut log, short, 0);
    sent(&mut log, draft("long", agent("a"), "b"), 0);
    sent(&mut log, draft("other", agent("a"), "c"), 0);
    log.ack(
        &MessageId::from_string("other"),
        &reader("c"),
        at(1),
        &cid(),
    )
    .unwrap();
    let b = AgentId::from_string("b");

    assert_eq!(log.waiting_for(&b, at(1)), 2);
    assert_eq!(log.waiting_for(&b, at(MINUTE)), 1, "past its TTL");
    assert_eq!(log.waiting_for(&AgentId::from_string("c"), at(1)), 0);
    assert_eq!(inbox_notice(0), None);
    let one = inbox_notice(1).unwrap();
    assert!(
        one.starts_with("[Cortex] 1 message from other agents"),
        "{one}"
    );
    assert!(one.contains("read_messages") && one.contains("ack_message"));
    assert!(!one.contains("body of"));
    assert!(inbox_notice(2).unwrap().starts_with("[Cortex] 2 messages "));
}

#[test]
fn a_topic_must_fit_the_kind_and_travels_with_the_task_it_names() {
    let mut log = MessageLog::default();
    let mut help = draft("help", agent("a"), "b");
    help.topic = Topic::Help;
    assert_eq!(
        code(post(&mut log, help.clone(), 0)),
        "message.invalid_topic"
    );
    help.kind = MessageKind::Request;
    help.task_id = Some(TaskId::from_string("t1"));
    let stored = sent(&mut log, help, 0);
    assert_eq!(stored.topic(), Topic::Help);
    assert_eq!(stored.task_id().map(TaskId::as_str), Some("t1"));

    let mut result = draft("result", agent("b"), "a");
    result.topic = Topic::Result;
    result.kind = MessageKind::Request;
    assert_eq!(
        code(post(&mut log, result.clone(), 1)),
        "message.invalid_topic",
        "a result never asks"
    );
    result.kind = MessageKind::Status;
    sent(&mut log, result, 1);

    for topic in [Topic::Finding, Topic::Decision, Topic::Blocker] {
        for kind in MessageKind::ALL {
            assert!(topic.fits(kind), "{} as {}", topic.as_str(), kind.as_str());
        }
    }
    assert_eq!(
        log.messages().len(),
        2,
        "refused topics store nothing; the clarification check runs like help's"
    );
    assert!(!Topic::Clarification.fits(MessageKind::Status));
    for topic in Topic::ALL {
        assert_eq!(Topic::parse(topic.as_str()), Some(topic));
    }
}

#[test]
fn a_message_stored_before_topics_reads_as_chat_and_a_chat_record_keeps_its_old_shape() {
    let mut log = MessageLog::default();
    let chat = sent(&mut log, draft("m1", agent("a"), "b"), 0);
    let record = serde_json::to_value(&chat).unwrap();
    assert!(record.get("topic").is_none() && record.get("task_id").is_none());
    let back: Message = serde_json::from_value(record).unwrap();
    assert_eq!(back.topic(), Topic::Chat);
    assert_eq!(back.task_id(), None);

    let coordinator = serde_json::to_value(Recipient::Coordinator).unwrap();
    assert_eq!(coordinator, serde_json::json!({"kind": "coordinator"}));
}
