-- Database tests for the beta registration functions (migration 20261014220000_beta_registration.sql and the
-- migrations after it, up to 20261016120000_beta_installer_metadata.sql).
-- Run the whole file as one statement (Supabase SQL editor or the MCP execute_sql tool). It works on scratch
-- programs (and a scratch storage bucket) and always ends by raising an exception, so everything it wrote is rolled
-- back:
--   success -> ERROR: BETA_SQL_TESTS_PASSED checks=<n>
--   failure -> ERROR: <the failed check>
-- now() is constant inside one transaction, so expiry is simulated by moving timestamps back.
do $$
declare
  P constant text := 'selftest-sql';
  P2 constant text := 'selftest-sql2';
  P3 constant text := 'selftest-sql3';
  B constant text := 'selftest-sql-installers';
  O constant text := 'windows/x64/0.2.0/Cortex_0.2.0_x64-setup.exe';
  v_token3 text;
  v_sha text;
  r jsonb;
  r2 jsonb;
  s jsonb;
  n integer := 0;
  v_code text;
  v_wrong text;
  v_bo_code text;
  v_cy_code text;
  v_di_code jsonb;
  v_token text;
  v_token2 text;
  v_cnt integer;
  i integer;
begin
  insert into beta.programs (id, capacity) values (P, 3);

  -- Input validation and unknown program.
  r := public.beta_register(P, '   ', 'a@example.invalid', 'ip-val');
  assert r->>'error' = 'invalid_name', format('blank name: %s', r); n := n + 1;
  r := public.beta_register(P, repeat('x', 81), 'a@example.invalid', 'ip-val');
  assert r->>'error' = 'invalid_name', format('long name: %s', r); n := n + 1;
  r := public.beta_register(P, E'Ana\u0007', 'a@example.invalid', 'ip-val');
  assert r->>'error' = 'invalid_name', format('control char: %s', r); n := n + 1;
  r := public.beta_register(P, 'Ana', 'not-an-email', 'ip-val');
  assert r->>'error' = 'invalid_email', format('bad email: %s', r); n := n + 1;
  r := public.beta_register(P, 'Ana', 'a..b@example.invalid', 'ip-val');
  assert r->>'error' = 'invalid_email', format('double dot: %s', r); n := n + 1;
  r := public.beta_register('no-such-program', 'Ana', 'a@example.invalid', 'ip-val');
  assert r->>'error' = 'unknown_program', format('unknown program: %s', r); n := n + 1;

  -- Registration reserves a place and returns the code once; only its HMAC is stored.
  r := public.beta_register(P, '  Ana   Lima ', '  Ana@Example.Invalid ', 'ip-a');
  assert r->>'ok' = 'true' and r->>'state' = 'code_sent' and r->>'purpose' = 'register', format('register: %s', r);
  assert r->>'email' = 'ana@example.invalid', 'email normalised'; n := n + 1;
  assert r->>'code' ~ '^[0-9]{6}$', 'six-digit code'; n := n + 1;
  assert (r->>'hold_expires_at')::timestamptz = now() + interval '10 minutes', 'hold = code ttl'; n := n + 1;
  assert (r->>'resend_at')::timestamptz = now() + interval '60 seconds', 'resend cooldown'; n := n + 1;
  v_code := r->>'code';
  assert (select name = 'Ana Lima' and status = 'pending' and slot_no = 1
            from beta.participants where program_id = P and email = 'ana@example.invalid'), 'pending row'; n := n + 1;
  assert (select octet_length(c.code_hash) = 32 and position(convert_to(v_code, 'UTF8') in c.code_hash) = 0
            from beta.verification_codes c where c.id = (r->>'code_id')::uuid), 'code stored as hmac'; n := n + 1;
  s := public.beta_status(P);
  assert (s->>'held')::int = 1 and (s->>'occupied')::int = 0 and (s->>'available')::int = 2, format('status: %s', s);
  n := n + 1;
  r2 := public.beta_record_delivery((r->>'code_id')::uuid, true);
  assert r2->>'ok' = 'true' and r2->>'released' = 'false', format('delivery ok: %s', r2); n := n + 1;

  -- Wrong code counts an attempt; a malformed code does not.
  v_wrong := lpad(((v_code::integer + 1) % 1000000)::text, 6, '0');
  r := public.beta_verify(P, 'ana@example.invalid', v_wrong, 'ip-a');
  assert r->>'error' = 'invalid_code' and (r->>'attempts_left')::int = 4, format('wrong code: %s', r); n := n + 1;
  r := public.beta_verify(P, 'ana@example.invalid', '12ab56', 'ip-a');
  assert r->>'error' = 'invalid_code' and not (r ? 'attempts_left'), format('malformed: %s', r); n := n + 1;

  -- Correct code verifies (email matched case- and space-insensitively) and returns an access token.
  r := public.beta_verify(P, ' ANA@example.invalid ', v_code, 'ip-a');
  assert r->>'ok' = 'true' and r->>'state' = 'verified' and r->>'already_registered' = 'false', format('verify: %s', r);
  assert (r->'participant'->>'slot_no')::int = 1 and r->>'installer_available' = 'false', 'verify payload'; n := n + 1;
  v_token := r->>'access_token';
  assert v_token ~ '^[A-Za-z0-9_-]{43}$', 'token format'; n := n + 1;
  assert (select access_token_hash = extensions.digest(v_token, 'sha256')
            from beta.participants where program_id = P and email = 'ana@example.invalid'), 'token stored hashed'; n := n + 1;
  s := public.beta_status(P);
  assert (s->>'occupied')::int = 1 and (s->>'held')::int = 0 and (s->>'available')::int = 2, format('status: %s', s);
  n := n + 1;

  -- Replay of a consumed code fails.
  r := public.beta_verify(P, 'ana@example.invalid', v_code, 'ip-a');
  assert r->>'error' = 'invalid_code', format('replay: %s', r); n := n + 1;

  -- Installer eligibility.
  r := public.beta_access(P, v_token, 'ip-a');
  assert r->>'ok' = 'true' and r->'participant'->>'email' = 'ana@example.invalid', format('access: %s', r); n := n + 1;
  r := public.beta_access(P, repeat('A', 43), 'ip-a');
  assert r->>'error' = 'unauthorized', 'forged token'; n := n + 1;
  r := public.beta_access(P, 'short', 'ip-a');
  assert r->>'error' = 'unauthorized', 'malformed token'; n := n + 1;
  r := public.beta_access(P, null, 'ip-a');
  assert r->>'error' = 'unauthorized', 'null token'; n := n + 1;
  r := public.beta_access('cortex-beta', v_token, 'ip-a');
  assert r->>'error' = 'unauthorized', 'token of another program'; n := n + 1;
  update beta.participants set access_expires_at = now() - interval '1 second'
   where program_id = P and email = 'ana@example.invalid';
  r := public.beta_access(P, v_token, 'ip-a');
  assert r->>'error' = 'unauthorized', 'expired token'; n := n + 1;

  -- An address that already holds a place: register again gets a sign-in code, name is not overwritten.
  r := public.beta_register(P, 'Someone Else', 'ana@example.invalid', 'ip-b');
  assert r->>'error' = 'cooldown', format('send cooldown applies to members too: %s', r); n := n + 1;
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|ana@example.invalid');
  r := public.beta_register(P, 'Someone Else', 'ana@example.invalid', 'ip-b');
  assert r->>'ok' = 'true' and r->>'purpose' = 'restore' and r ? 'code'
     and (r->>'hold_expires_at')::timestamptz = now() + interval '10 minutes',
    format('member register looks like a new registration: %s', r); n := n + 1;
  assert (select name from beta.participants where program_id = P and email = 'ana@example.invalid') = 'Ana Lima',
    'name kept'; n := n + 1;
  s := public.beta_status(P);
  assert (s->>'occupied')::int = 1 and (s->>'held')::int = 0, 'no second place for a member'; n := n + 1;
  r := public.beta_verify(P, 'ana@example.invalid', r->>'code', 'ip-b');
  assert r->>'ok' = 'true' and r->>'already_registered' = 'true' and (r->'participant'->>'slot_no')::int = 1,
    format('restore verify: %s', r); n := n + 1;
  v_token2 := r->>'access_token';
  assert v_token2 <> v_token, 'token rotated'; n := n + 1;
  r := public.beta_access(P, v_token2, 'ip-b');
  assert r->>'ok' = 'true', 'new token works'; n := n + 1;
  assert r ? 'installer' and jsonb_typeof(r->'installer') = 'null' and r->>'installer_available' = 'false',
    format('access before any installer is published: %s', r); n := n + 1;

  -- Restore answers the same for members and strangers; only members get a code.
  r2 := public.beta_restore(P, 'nobody@example.invalid', 'ip-c');
  assert r2->>'ok' = 'true' and r2->>'state' = 'code_sent' and not (r2 ? 'code'), format('stranger restore: %s', r2);
  n := n + 1;
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|ana@example.invalid');
  r := public.beta_restore(P, 'ana@example.invalid', 'ip-c');
  assert r ? 'code' and r->>'purpose' = 'restore', format('member restore: %s', r); n := n + 1;
  -- (code, code_id, send_to and send_name are for the Edge Function only; it never forwards them to the browser)
  assert r->>'send_name' = 'Ana Lima', format('member restore greets the stored name: %s', r);
  assert (select array_agg(k order by k) from jsonb_object_keys(r - 'code' - 'code_id' - 'send_to' - 'send_name' - 'email') k)
       = (select array_agg(k order by k) from jsonb_object_keys(r2 - 'email') k), 'restore answers have the same keys';
  n := n + 1;
  r := public.beta_restore(P, 'ana@example.invalid', 'ip-c');
  assert r->>'error' = 'cooldown' and (r->>'retry_after')::int between 1 and 60, format('member cooldown: %s', r);
  r2 := public.beta_restore(P, 'nobody@example.invalid', 'ip-c');
  assert r2->>'error' = 'cooldown', format('stranger cooldown: %s', r2); n := n + 1;

  -- Repeated submission while confirming: no new code, no second email.
  r := public.beta_register(P, 'Bo', 'bo@example.invalid', 'ip-d');
  assert r ? 'code', 'bo registered'; v_bo_code := r->>'code';
  r2 := public.beta_register(P, 'Bo', 'bo@example.invalid', 'ip-d');
  assert r2->>'ok' = 'true' and r2->>'state' = 'code_sent' and not (r2 ? 'code'), format('repeat: %s', r2); n := n + 1;
  assert (select count(*) from beta.verification_codes c join beta.participants pp on pp.id = c.participant_id
           where pp.program_id = P and pp.email = 'bo@example.invalid') = 1, 'one code only'; n := n + 1;

  -- Capacity 3: Ana verified (1), Bo pending (2), Cy takes the last place; then the program is full.
  r := public.beta_register(P, 'Cy', 'cy@example.invalid', 'ip-e');
  assert r->>'ok' = 'true', format('cy: %s', r); v_cy_code := r->>'code';
  assert (select slot_no from beta.participants where program_id = P and email = 'cy@example.invalid') = 3, 'slot 3';
  s := public.beta_status(P);
  assert (s->>'available')::int = 0 and (s->>'held')::int = 2 and (s->>'occupied')::int = 1, format('full: %s', s);
  n := n + 1;
  r := public.beta_register(P, 'Di', 'di@example.invalid', 'ip-f');
  assert r->>'error' = 'full', format('fourth: %s', r); n := n + 1;
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|ana@example.invalid');
  r := public.beta_register(P, 'Ana', 'ana@example.invalid', 'ip-f');
  assert r->>'error' = 'full', format('member sees full like everyone: %s', r); n := n + 1;
  r := public.beta_register(P, 'Bo', 'bo@example.invalid', 'ip-f');
  assert r->>'ok' = 'true' and not (r ? 'code'), format('pending still confirming when full: %s', r); n := n + 1;

  -- Storage-level guarantees, independent of the functions.
  begin
    insert into beta.participants (program_id, name, email, status, slot_no, verified_at)
    values (P, 'Ev', 'ev@example.invalid', 'verified', 4, now());
    assert false, 'slot 4 of 3 accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    insert into beta.participants (program_id, name, email, status, slot_no, verified_at)
    values (P, 'Ev', 'ev@example.invalid', 'verified', 3, now());
    assert false, 'duplicate slot accepted';
  exception when unique_violation then n := n + 1;
  end;
  begin
    insert into beta.participants (program_id, name, email, status) values (P, 'Ana', 'ana@example.invalid', 'expired');
    assert false, 'duplicate email accepted';
  exception when unique_violation then n := n + 1;
  end;
  begin
    insert into beta.participants (program_id, name, email, status, slot_no) values (P, 'Ev', 'ev@example.invalid', 'pending', 4);
    assert false, 'pending without hold accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    update beta.programs set capacity = 2 where id = P;
    assert false, 'capacity below a used slot accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    insert into beta.participants (program_id, name, email, status) values (P, 'Ev', 'EV@example.invalid', 'expired');
    assert false, 'non-normalised email accepted';
  exception when check_violation then n := n + 1;
  end;

  -- An expired hold releases the place before anything is counted; the old code stops working.
  update beta.participants
     set hold_started_at = now() - interval '40 minutes', hold_expires_at = now() - interval '30 minutes'
   where program_id = P and email = 'cy@example.invalid';
  s := public.beta_status(P);
  assert (s->>'available')::int = 1 and (s->>'held')::int = 1, format('expired hold not counted: %s', s); n := n + 1;
  r := public.beta_register(P, 'Di', 'di@example.invalid', 'ip-g');
  assert r->>'ok' = 'true' and r ? 'code', format('di takes the freed place: %s', r);
  v_di_code := r;
  assert (select slot_no from beta.participants where program_id = P and email = 'di@example.invalid') = 3, 'slot reused';
  assert (select status = 'expired' and slot_no is null from beta.participants
           where program_id = P and email = 'cy@example.invalid'), 'cy released'; n := n + 1;
  r := public.beta_verify(P, 'cy@example.invalid', v_cy_code, 'ip-g');
  assert r->>'error' = 'expired', format('expired verify: %s', r); n := n + 1;
  r := public.beta_resend(P, 'cy@example.invalid', 'ip-g');
  assert r->>'error' = 'expired', format('expired resend: %s', r); n := n + 1;
  r := public.beta_register(P, 'Cy', 'cy@example.invalid', 'ip-g');
  assert r->>'error' = 'full', format('re-register while full: %s', r); n := n + 1;

  -- A code that cannot be delivered releases its place at once.
  r := public.beta_record_delivery((v_di_code->>'code_id')::uuid, false);
  assert r->>'released' = 'true', format('delivery failed: %s', r);
  assert (select status = 'expired' and slot_no is null from beta.participants
           where program_id = P and email = 'di@example.invalid'), 'di released';
  s := public.beta_status(P);
  assert (s->>'available')::int = 1, format('place back: %s', s); n := n + 1;
  r := public.beta_verify(P, 'di@example.invalid', v_di_code->>'code', 'ip-g');
  assert r->>'error' = 'expired', format('undelivered code unusable: %s', r); n := n + 1;

  -- Attempt limit: the fifth wrong code burns the code; even the right one is refused afterwards.
  v_wrong := lpad(((v_bo_code::integer + 1) % 1000000)::text, 6, '0');
  for i in 1..4 loop
    r := public.beta_verify(P, 'bo@example.invalid', v_wrong, 'ip-h' || i);
    assert r->>'error' = 'invalid_code' and (r->>'attempts_left')::int = 5 - i, format('attempt %s: %s', i, r);
  end loop;
  r := public.beta_verify(P, 'bo@example.invalid', v_wrong, 'ip-h5');
  assert r->>'error' = 'too_many_attempts', format('fifth: %s', r); n := n + 1;
  r := public.beta_verify(P, 'bo@example.invalid', v_bo_code, 'ip-h6');
  assert r->>'error' = 'too_many_attempts', format('right code after lockout: %s', r); n := n + 1;
  assert (select status from beta.participants where program_id = P and email = 'bo@example.invalid') = 'pending',
    'not verified by lockout'; n := n + 1;

  -- Resend issues a new code (the old one dies) and the new one verifies.
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|bo@example.invalid');
  r := public.beta_resend(P, 'bo@example.invalid', 'ip-i');
  assert r->>'ok' = 'true' and r ? 'code' and r->>'purpose' = 'register', format('resend: %s', r); n := n + 1;
  r2 := public.beta_resend(P, 'bo@example.invalid', 'ip-i');
  assert r2->>'error' = 'cooldown', format('resend cooldown: %s', r2); n := n + 1;
  r := public.beta_verify(P, 'bo@example.invalid', r->>'code', 'ip-i');
  assert r->>'ok' = 'true' and r->>'already_registered' = 'false', format('verify after resend: %s', r); n := n + 1;

  -- Resend for an unknown address: same answer, nothing issued.
  r := public.beta_resend(P, 'ghost@example.invalid', 'ip-j');
  assert r->>'ok' = 'true' and not (r ? 'code'), format('ghost resend: %s', r); n := n + 1;

  -- The hold never extends past hold_started_at + hold_max (30 min).
  r := public.beta_register(P, 'Fy', 'fy@example.invalid', 'ip-k');
  assert r->>'ok' = 'true', format('fy: %s', r);
  update beta.participants
     set hold_started_at = now() - interval '25 minutes', hold_expires_at = now() + interval '1 minute'
   where program_id = P and email = 'fy@example.invalid';
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|fy@example.invalid');
  r := public.beta_resend(P, 'fy@example.invalid', 'ip-k');
  assert (r->>'hold_expires_at')::timestamptz = now() + interval '5 minutes'
     and (r->>'code_expires_at')::timestamptz = now() + interval '5 minutes', format('hold cap: %s', r); n := n + 1;

  -- A restore code that expires reports code_expired.
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|ana@example.invalid');
  r := public.beta_restore(P, 'ana@example.invalid', 'ip-l');
  update beta.verification_codes
     set created_at = now() - interval '20 minutes', expires_at = now() - interval '10 minutes'
   where id = (r->>'code_id')::uuid;
  -- Keep it the newest code: Ana's earlier codes were issued at the same frozen now().
  update beta.verification_codes
     set created_at = now() - interval '2 hours', expires_at = now() - interval '110 minutes'
   where participant_id = (select id from beta.participants where program_id = P and email = 'ana@example.invalid')
     and id <> (r->>'code_id')::uuid;
  r2 := public.beta_verify(P, 'ana@example.invalid', r->>'code', 'ip-l');
  assert r2->>'error' = 'code_expired', format('restore code expired: %s', r2); n := n + 1;
  r2 := public.beta_verify(P, 'ana@example.invalid', r->>'code', 'ip-l');
  assert r2->>'error' = 'code_expired', format('still expired: %s', r2); n := n + 1;

  -- Hourly send cap per address (5), independent of the cooldown.
  for i in 1..5 loop
    update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|cap@example.invalid');
    r := public.beta_restore(P, 'cap@example.invalid', 'ip-m' || i);
    assert r->>'ok' = 'true', format('send %s: %s', i, r);
  end loop;
  update beta.send_gates set next_send_at = '-infinity' where subject = beta.hmac('send|cap@example.invalid');
  r := public.beta_restore(P, 'cap@example.invalid', 'ip-m6');
  assert r->>'error' = 'cooldown' and (r->>'retry_after')::int > 60, format('hourly cap: %s', r); n := n + 1;

  -- Per-IP rate limit on registration (10 per hour), with a retry hint.
  for i in 1..10 loop
    r := public.beta_register(P, '', 'x@example.invalid', 'ip-flood');
    assert r->>'error' = 'invalid_name', format('flood %s: %s', i, r);
  end loop;
  r := public.beta_register(P, 'Ok', 'ok@example.invalid', 'ip-flood');
  assert r->>'error' = 'rate_limited' and (r->>'retry_after')::int > 0, format('ip limit: %s', r); n := n + 1;

  -- Per-IP rate limit on verification (30 per 10 minutes).
  for i in 1..30 loop
    r := public.beta_verify(P, 'nobody@example.invalid', '000000', 'ip-brute');
  end loop;
  r := public.beta_verify(P, 'nobody@example.invalid', '000000', 'ip-brute');
  assert r->>'error' = 'rate_limited', format('verify ip limit: %s', r); n := n + 1;

  -- Rate-limit subjects and send gates are stored as HMACs, never as the raw IP or address.
  assert not exists (select 1 from beta.rate_limits where position(convert_to('ip-flood', 'UTF8') in subject) > 0),
    'raw ip stored'; n := n + 1;

  -- Hardening (migration 20261014233000), on a second scratch program with room to spare.
  insert into beta.programs (id, capacity) values (P2, 5);

  -- Aliases of one mailbox are one participant; the code goes to the address that registered.
  r := public.beta_register(P2, 'Gi', 'gi.doe+beta@googlemail.com', 'ip-p1');
  assert r ? 'code' and r->>'send_to' = 'gi.doe+beta@googlemail.com' and r->>'send_name' = 'Gi', format('alias register: %s', r);
  v_code := r->>'code';
  assert (select email_canonical from beta.participants where program_id = P2) = 'gidoe@gmail.com', 'canonical form';
  n := n + 1;
  r2 := public.beta_register(P2, 'Gi again', 'GIDOE@gmail.com', 'ip-p2');
  assert r2->>'ok' = 'true' and not (r2 ? 'code'), format('alias is the same participant: %s', r2);
  assert (select count(*) from beta.participants where program_id = P2) = 1, 'no second place for an alias'; n := n + 1;
  r := public.beta_verify(P2, 'gidoe@gmail.com', v_code, 'ip-p1');
  assert r->>'ok' = 'true' and r->'participant'->>'email' = 'gi.doe+beta@googlemail.com', format('verify by alias: %s', r);
  n := n + 1;

  -- A member's /register answer is indistinguishable from a new address's (apart from the email echoed back).
  update beta.send_gates set next_send_at = '-infinity';
  r := public.beta_register(P2, 'X', 'gi.doe@gmail.com', 'ip-p3');
  r2 := public.beta_register(P2, 'Hu', 'hu@example.invalid', 'ip-p4');
  assert r ? 'code' and r2 ? 'code', format('both issued: %s / %s', r, r2);
  assert r->>'send_to' = 'gi.doe+beta@googlemail.com', 'member code goes to the registered address';
  assert r->>'send_name' = 'Gi' and r2->>'send_name' = 'Hu', format('greeted by the stored name, not the typed one: %s', r);
  assert (r - 'code' - 'code_id' - 'email' - 'send_to' - 'send_name' - 'purpose') = (r2 - 'code' - 'code_id' - 'email' - 'send_to' - 'send_name' - 'purpose'),
    format('member vs new: %s / %s', r, r2); n := n + 1;

  -- At most two unconfirmed holds per client network, and members from that network get the same answer.
  r := public.beta_register(P2, 'Iv', 'iv@example.invalid', 'ip-p4');
  assert r ? 'code', format('second hold: %s', r); v_di_code := r;
  r := public.beta_register(P2, 'Jo', 'jo@example.invalid', 'ip-p4');
  assert r->>'error' = 'rate_limited' and (r->>'retry_after')::int between 1 and 600, format('third hold: %s', r);
  n := n + 1;
  update beta.send_gates set next_send_at = '-infinity';
  r := public.beta_register(P2, 'Gi', 'gidoe@gmail.com', 'ip-p4');
  assert r->>'error' = 'rate_limited', format('member from that network: %s', r); n := n + 1;

  -- Delivery: a failed first code releases the place; a failed resend after a delivered code keeps it.
  r := public.beta_record_delivery((r2->>'code_id')::uuid, true);
  update beta.send_gates set next_send_at = '-infinity';
  r := public.beta_resend(P2, 'hu@example.invalid', 'ip-p5');
  assert r ? 'code', format('hu resend: %s', r);
  r := public.beta_record_delivery((r->>'code_id')::uuid, false);
  assert r->>'released' = 'false', format('failed resend keeps the place: %s', r);
  assert (select status = 'pending' and slot_no is not null from beta.participants
           where program_id = P2 and email = 'hu@example.invalid'), 'hu still holds'; n := n + 1;
  r := public.beta_record_delivery((v_di_code->>'code_id')::uuid, false);
  assert r->>'released' = 'true', format('failed first code releases: %s', r);
  assert (select status from beta.participants where program_id = P2 and email = 'iv@example.invalid') = 'expired',
    'iv released'; n := n + 1;

  -- Daily cap of 20 wrong codes per address across all its codes; then even the right code is refused.
  r := public.beta_register(P2, 'Ka', 'ka@example.invalid', 'ip-p6');
  assert r ? 'code', format('ka: %s', r);
  for i in 1..20 loop
    if i > 1 and (i - 1) % 5 = 0 then
      update beta.send_gates set next_send_at = '-infinity';
      r := public.beta_resend(P2, 'ka@example.invalid', 'ip-p6');
      assert r ? 'code', format('ka resend before guess %s: %s', i, r);
    end if;
    v_wrong := lpad((((r->>'code')::integer + 1) % 1000000)::text, 6, '0');
    r2 := public.beta_verify(P2, 'ka@example.invalid', v_wrong, 'ip-q' || i);
    if i = 20 then
      assert r2->>'error' = 'too_many_attempts' and (r2->>'retry_after')::int > 0, format('20th wrong: %s', r2);
    elsif i % 5 = 0 then
      assert r2->>'error' = 'too_many_attempts' and not (r2 ? 'retry_after'), format('per-code lock %s: %s', i, r2);
    else
      assert r2->>'error' = 'invalid_code', format('wrong %s: %s', i, r2);
    end if;
  end loop;
  n := n + 1;
  update beta.send_gates set next_send_at = '-infinity';
  r := public.beta_resend(P2, 'ka@example.invalid', 'ip-p6');
  r2 := public.beta_verify(P2, 'ka@example.invalid', r->>'code', 'ip-q21');
  assert r2->>'error' = 'too_many_attempts' and (r2->>'retry_after')::int > 0, format('right code after cap: %s', r2);
  assert (select status from beta.participants where program_id = P2 and email = 'ka@example.invalid') = 'pending',
    'not verified past the cap'; n := n + 1;

  -- Junk does not consume global capacity: no 'register:all' / 'verify:all' buckets exist any more.
  assert not exists (select 1 from beta.rate_limits where bucket in ('register:all', 'verify:all')), 'old global buckets';
  assert exists (select 1 from beta.rate_limits where bucket = 'send:all'), 'send:all counts real sends'; n := n + 1;

  -- Installer metadata (migration 20261016120000), on a third scratch program with its own scratch bucket and a
  -- verified participant inserted directly (the registration flow is covered above).
  insert into storage.buckets (id, name, public, file_size_limit) values (B, B, false, 209715200);
  insert into beta.programs (id, capacity, installer_bucket) values (P3, 2, B);
  v_token3 := translate(rtrim(encode(extensions.gen_random_bytes(32), 'base64'), '='), '+/', '-_');
  insert into beta.participants (program_id, name, email, status, slot_no, verified_at, access_token_hash, access_expires_at)
  values (P3, 'Lu', 'lu@example.invalid', 'verified', 1, now(), extensions.digest(v_token3, 'sha256'), now() + interval '1 day');
  v_sha := encode(extensions.digest('cortex-selftest-installer', 'sha256'), 'hex');

  r := public.beta_access(P3, v_token3, 'ip-inst');
  assert r->>'ok' = 'true' and jsonb_typeof(r->'installer') = 'null' and r->>'installer_available' = 'false',
    format('unpublished installer: %s', r); n := n + 1;

  -- Publishing checks its inputs before anything else.
  r := public.beta_publish_installer('no-such-program', O, '0.2.0', v_sha);
  assert r->>'error' = 'unknown_program', format('publish to unknown program: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, '0.2.0', 'abc');
  assert r->>'error' = 'invalid_request' and r->>'field' = 'sha256', format('short sha: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, '0.2.0', repeat('g', 64));
  assert r->>'error' = 'invalid_request' and r->>'field' = 'sha256', format('non-hex sha: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, '0.2.0', null);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'sha256', format('null sha: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, 'v0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'version', format('prefixed version: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, '0.2', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'version', format('short version: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, O, null, v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'version', format('null version: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, '/' || O, '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('leading slash: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows/../Cortex_0.2.0_x64-setup.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('dot-dot: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows/x64/0.2.0/Cortex_0.2.0_x64.msi', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('not an exe: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, repeat('a', 197) || '.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('201-character path: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows//Cortex_0.2.0_x64-setup.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('empty segment: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows/x64/it''s.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('quote in path: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, null, '0.2.0', v_sha);
  assert r->>'error' = 'invalid_request' and r->>'field' = 'object', format('null path: %s', r); n := n + 1;

  -- The object must exist in the program's bucket, with a size within the bucket limit.
  r := public.beta_publish_installer(P3, O, '0.2.0', v_sha);
  assert r->>'error' = 'object_not_found', format('missing object: %s', r); n := n + 1;
  r := public.beta_publish_installer(P, O, '0.2.0', v_sha);
  assert r->>'error' = 'object_not_found', format('program without a bucket: %s', r); n := n + 1;
  insert into storage.objects (bucket_id, name, metadata) values
    (B, 'windows/x64/0.2.0/nosize.exe', '{"mimetype": "application/x-msdownload"}'::jsonb),
    (B, 'windows/x64/0.2.0/huge.exe', '{"size": 209715201}'::jsonb),
    (B, 'windows/x64/0.2.0/empty.exe', '{"size": 0}'::jsonb),
    (B, O, '{"size": 88342123, "mimetype": "application/x-msdownload"}'::jsonb);
  r := public.beta_publish_installer(P3, 'windows/x64/0.2.0/nosize.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_size', format('no size: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows/x64/0.2.0/huge.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_size', format('over the bucket limit: %s', r); n := n + 1;
  r := public.beta_publish_installer(P3, 'windows/x64/0.2.0/empty.exe', '0.2.0', v_sha);
  assert r->>'error' = 'invalid_size', format('empty file: %s', r); n := n + 1;
  insert into storage.buckets (id, name, public, file_size_limit) values (B || '2', B || '2', false, 209715200);
  update beta.programs set installer_bucket = B || '2' where id = P2;
  r := public.beta_publish_installer(P2, O, '0.2.0', v_sha);
  assert r->>'error' = 'object_not_found', format('object of another bucket: %s', r); n := n + 1;
  assert (select installer_object is null and installer_version is null and installer_size is null
             and installer_sha256 is null and installer_published_at is null
            from beta.programs where id = P3), 'a refused publish records nothing'; n := n + 1;

  -- A valid publish records the five columns (sha lowercased) and access describes the installer.
  r := public.beta_publish_installer(P3, O, '0.2.0', upper(v_sha));
  assert r = jsonb_build_object('ok', true, 'version', '0.2.0', 'object', O, 'size_bytes', 88342123),
    format('publish: %s', r); n := n + 1;
  assert (select installer_object = O and installer_version = '0.2.0' and installer_size = 88342123
             and installer_sha256 = v_sha and installer_published_at = now() and installer_bucket = B
            from beta.programs where id = P3), 'publish stored the metadata'; n := n + 1;
  r := public.beta_access(P3, v_token3, 'ip-inst');
  assert r->>'ok' = 'true' and r->>'installer_available' = 'true', format('published access: %s', r);
  assert (select array_agg(k order by k) from jsonb_object_keys(r->'installer') k)
       = array['file_name', 'published_at', 'sha256', 'size_bytes', 'version'], format('installer keys: %s', r);
  assert r->'installer'->>'version' = '0.2.0'
     and r->'installer'->>'file_name' = 'Cortex_0.2.0_x64-setup.exe'
     and (r->'installer'->'size_bytes') = to_jsonb(88342123)
     and r->'installer'->>'sha256' = v_sha
     and (r->'installer'->>'published_at')::timestamptz = now(), format('installer metadata: %s', r); n := n + 1;
  -- (installer_bucket and installer_object are for the Edge Function's signer; it never forwards them)
  assert r->>'installer_bucket' = B and r->>'installer_object' = O, format('signer fields: %s', r); n := n + 1;

  -- The table keeps the metadata whole and tied to an object, whoever writes it.
  begin
    update beta.programs set installer_version = null where id = P3;
    assert false, 'partial metadata accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    update beta.programs set installer_object = null where id = P3;
    assert false, 'metadata without an object accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    update beta.programs set installer_sha256 = upper(installer_sha256) where id = P3;
    assert false, 'uppercase sha accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    update beta.programs set installer_size = 209715201 where id = P3;
    assert false, 'size over the bucket limit accepted';
  exception when check_violation then n := n + 1;
  end;
  begin
    update beta.programs set installer_version = '0.2.0-beta' where id = P3;
    assert false, 'non-numeric version accepted';
  exception when check_violation then n := n + 1;
  end;

  -- Unpublishing clears all five columns; the bucket stays, access shows no installer again.
  r := public.beta_unpublish_installer('no-such-program');
  assert r->>'error' = 'unknown_program', format('unpublish unknown program: %s', r); n := n + 1;
  r := public.beta_unpublish_installer(P3);
  assert r->>'ok' = 'true', format('unpublish: %s', r);
  assert (select installer_object is null and installer_version is null and installer_size is null
             and installer_sha256 is null and installer_published_at is null and installer_bucket = B
            from beta.programs where id = P3), 'unpublish cleared the columns'; n := n + 1;
  r := public.beta_access(P3, v_token3, 'ip-inst');
  assert r->>'ok' = 'true' and jsonb_typeof(r->'installer') = 'null' and r->>'installer_available' = 'false'
     and jsonb_typeof(r->'installer_object') = 'null', format('access after unpublish: %s', r); n := n + 1;

  -- Privileges: nothing for anon/authenticated; service_role only through the functions.
  set local role anon;
  begin perform public.beta_status(P); assert false, 'anon ran beta_status';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform public.beta_access(P, v_token2, 'ip-z'); assert false, 'anon ran beta_access';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform 1 from beta.participants; assert false, 'anon read participants';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform public.beta_publish_installer(P3, O, '0.2.0', v_sha); assert false, 'anon published an installer';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform public.beta_unpublish_installer(P3); assert false, 'anon unpublished an installer';
  exception when insufficient_privilege then n := n + 1; end;
  reset role;
  set local role authenticated;
  begin perform public.beta_verify(P, 'ana@example.invalid', '000000', 'ip-z'); assert false, 'authenticated ran verify';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform 1 from beta.verification_codes; assert false, 'authenticated read codes';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform public.beta_publish_installer(P3, O, '0.2.0', v_sha); assert false, 'authenticated published an installer';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform public.beta_unpublish_installer(P3); assert false, 'authenticated unpublished an installer';
  exception when insufficient_privilege then n := n + 1; end;
  reset role;
  set local role service_role;
  s := public.beta_status(P);
  assert s->>'ok' = 'true', 'service_role runs beta_status'; n := n + 1;
  begin perform 1 from beta.participants; assert false, 'service_role read participants directly';
  exception when insufficient_privilege then n := n + 1; end;
  begin perform beta.new_code(); assert false, 'service_role ran a helper';
  exception when insufficient_privilege then n := n + 1; end;
  r := public.beta_publish_installer(P3, O, '0.2.0', v_sha);
  assert r->>'ok' = 'true', format('service_role publishes an installer: %s', r); n := n + 1;
  r := public.beta_unpublish_installer(P3);
  assert r->>'ok' = 'true', format('service_role unpublishes an installer: %s', r); n := n + 1;
  begin update beta.programs set installer_version = null where id = P3; assert false, 'service_role wrote programs directly';
  exception when insufficient_privilege then n := n + 1; end;
  reset role;

  raise exception 'BETA_SQL_TESTS_PASSED checks=%', n;
end;
$$;
