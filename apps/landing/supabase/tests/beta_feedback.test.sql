-- Database tests for beta feedback (migration 20261101120000_beta_feedback.sql).
-- Run the whole file as one statement (Supabase SQL editor or the MCP execute_sql tool). It works on scratch
-- participants and always ends by raising an exception, so everything it wrote is rolled back:
--   success -> ERROR: BETA_FEEDBACK_SQL_TESTS_PASSED checks=<n>
--   failure -> ERROR: <the failed check>
-- now() is constant inside one transaction, so expiry is simulated by moving the timestamp back.
do $$
declare
  P constant text := 'selftest-feedback';
  T_A constant text := repeat('A', 43);
  T_B constant text := repeat('B', 43);
  T_C constant text := repeat('C', 43);
  v_a uuid;
  v_b uuid;
  r jsonb;
  n integer := 0;
  i integer;
begin
  insert into beta.programs (id, capacity) values (P, 10);
  insert into beta.participants (program_id, name, email, status, slot_no, verified_at, access_token_hash, access_expires_at)
    values (P, 'Ana Lima', 'ana@example.invalid', 'verified', 1, now(), extensions.digest(T_A, 'sha256'), now() + interval '1 day')
    returning id into v_a;
  insert into beta.participants (program_id, name, email, status, slot_no, verified_at, access_token_hash, access_expires_at)
    values (P, 'Bruno Costa', 'bruno@example.invalid', 'verified', 2, now(), extensions.digest(T_B, 'sha256'), now() + interval '1 day')
    returning id into v_b;
  insert into beta.participants (program_id, name, email, status, slot_no, verified_at, access_token_hash, access_expires_at)
    values (P, 'Caio Dias', 'caio@example.invalid', 'verified', 3, now(), extensions.digest(T_C, 'sha256'), now() - interval '1 second');

  -- A valid submission is stored for its participant, trimmed, as new; the answer is ok and nothing else.
  r := public.beta_submit_feedback(P, T_A, 'bug', '  The window freezes.  ', '0.2.0', 'windows', 'ip-valid');
  assert r = '{"ok": true}'::jsonb, format('valid: %s', r); n := n + 1;
  assert (select participant_id = v_a and message = 'The window freezes.' and status = 'new' and platform = 'windows'
            and app_version = '0.2.0' from beta.feedback where participant_id = v_a), 'row for the participant'; n := n + 1;

  -- Unknown, malformed and expired tokens are all unauthorized and store nothing.
  r := public.beta_submit_feedback(P, 'short', 'bug', 'text', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'unauthorized', format('malformed token: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, repeat('D', 43), 'bug', 'text', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'unauthorized', format('unknown token: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, T_C, 'bug', 'text', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'unauthorized', format('expired token: %s', r); n := n + 1;
  r := public.beta_submit_feedback('no-such-program', T_A, 'bug', 'text', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'unauthorized', format('unknown program: %s', r); n := n + 1;

  -- Invalid input is refused with invalid_request, for the valid token of a verified participant.
  r := public.beta_submit_feedback(P, T_A, 'praise', 'text', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'invalid_request', format('category: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, T_A, 'bug', 'text', '0.2.0', 'ios', 'ip-bad');
  assert r->>'error' = 'invalid_request', format('platform: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, T_A, 'bug', 'text', '0.2', 'windows', 'ip-bad');
  assert r->>'error' = 'invalid_request', format('version: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, T_A, 'bug', '   ', '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'invalid_request', format('blank message: %s', r); n := n + 1;
  r := public.beta_submit_feedback(P, T_A, 'bug', repeat('a', 4001), '0.2.0', 'windows', 'ip-bad');
  assert r->>'error' = 'invalid_request', format('message over 4000: %s', r); n := n + 1;
  assert (select count(*) = 1 from beta.feedback where participant_id = v_a), 'invalid input stores nothing'; n := n + 1;

  -- The participant limit is 10 accepted entries an hour; the 11th answers rate_limited with a wait, stores nothing.
  for i in 2..10 loop
    r := public.beta_submit_feedback(P, T_A, 'other', format('entry %s', i), '0.2.0', 'windows', 'ip-valid');
    assert r = '{"ok": true}'::jsonb, format('entry %s: %s', i, r);
  end loop;
  n := n + 1;
  r := public.beta_submit_feedback(P, T_A, 'other', 'entry 11', '0.2.0', 'windows', 'ip-valid');
  assert r->>'error' = 'rate_limited', format('eleventh: %s', r); n := n + 1;
  assert (r->>'retry_after')::integer between 1 and 3600, 'retry_after within the hour'; n := n + 1;
  assert (select count(*) = 10 from beta.feedback where participant_id = v_a), 'refused entry is not stored'; n := n + 1;

  -- Limits are per participant: another verified participant is not affected, and keeps the full message length.
  r := public.beta_submit_feedback(P, T_B, 'feature_request', repeat('x', 4000), '0.2.0', 'macos', 'ip-valid');
  assert r = '{"ok": true}'::jsonb, format('other participant: %s', r); n := n + 1;
  assert (select count(*) = 1 and max(char_length(message)) = 4000 from beta.feedback where participant_id = v_b),
    'other participant stored its own row'; n := n + 1;
  assert (select count(*) = 10 from beta.feedback where participant_id = v_a), 'one participant never adds to another'; n := n + 1;

  -- Nothing is granted to the Data API roles, and the function is callable by the server role only.
  assert (select relrowsecurity from pg_class where oid = 'beta.feedback'::regclass), 'row level security is on'; n := n + 1;
  assert not exists (
    select 1 from unnest(array['anon', 'authenticated', 'service_role']) as role_name,
                   unnest(array['SELECT', 'INSERT', 'UPDATE', 'DELETE']) as priv
     where has_table_privilege(role_name, 'beta.feedback', priv)
  ), 'no table privileges for the Data API roles'; n := n + 1;
  assert not exists (
    select 1 from information_schema.routine_privileges
     where routine_schema = 'public' and routine_name = 'beta_submit_feedback'
       and grantee in ('PUBLIC', 'anon', 'authenticated')
  ), 'not executable by public, anon or authenticated'; n := n + 1;
  assert has_function_privilege('service_role', 'public.beta_submit_feedback(text,text,text,text,text,text,text)', 'execute'),
    'executable by service_role'; n := n + 1;

  raise exception 'BETA_FEEDBACK_SQL_TESTS_PASSED checks=%', n;
end;
$$;
