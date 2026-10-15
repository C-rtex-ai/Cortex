-- Hardening of the beta registration after an adversarial review (follows 20261014220000_beta_registration.sql).
--
-- 1. Code guessing: besides 5 attempts per code, at most 20 wrong codes per address per day, across all codes
--    (re-issuing codes no longer resets the budget).
-- 2. Members get the same answer as anyone else on /register (hold_expires_at is no longer null for them).
-- 3. Global limits count only real email sends ('send:all'), never junk requests; 'register:all' and
--    'verify:all' are gone, so invalid traffic can no longer shut everyone out.
-- 4. At most 2 unconfirmed holds per client network at a time (the Edge Function sends IPv6 as its /64).
-- 5. A failed resend email no longer releases a place whose earlier code was delivered.
-- 6. Uniqueness is on a canonical address ('+tag' removed; dots ignored for gmail.com/googlemail.com), so one
--    mailbox cannot take several places; codes are still sent to the address that registered.

create function beta.canonical_email(p text) returns text
language sql immutable set search_path = '' as $$
  select case
    when p is null or p !~ '^[^@]+@[^@]+$' then p
    else (
      select case
        when parts.domain in ('gmail.com', 'googlemail.com') then replace(parts.base, '.', '') || '@gmail.com'
        else parts.base || '@' || parts.domain
      end
      from (
        select coalesce(nullif(split_part(split_part(p, '@', 1), '+', 1), ''), split_part(p, '@', 1)) as base,
               split_part(p, '@', 2) as domain
      ) as parts
    )
  end
$$;

alter table beta.participants
  add column email_canonical text generated always as (beta.canonical_email(email)) stored,
  add column hold_ip_hash bytea;
alter table beta.participants
  add constraint participants_email_canonical_key unique (program_id, email_canonical);

-- Hits already recorded in the current window (read only).
create function beta.rate_peek(p_bucket text, p_subject text, p_window interval) returns integer
language sql stable set search_path = '' as $$
  select coalesce((
    select r.hits from beta.rate_limits r
     where r.bucket = p_bucket
       and r.subject = beta.hmac('rl|' || p_bucket || '|' || coalesce(p_subject, ''))
       and r.window_start = date_bin(p_window, now(), timestamptz '2000-01-01 00:00:00+00')
  ), 0)
$$;

-- The send gate is keyed by the canonical address, so aliases share one cooldown and one hourly cap.
create or replace function beta.send_gate(p_email text, p_cooldown interval, p_per_hour integer) returns integer
language plpgsql set search_path = '' as $$
declare
  v_subject bytea := beta.hmac('send|' || beta.canonical_email(p_email));
  g beta.send_gates%rowtype;
begin
  insert into beta.send_gates (subject, next_send_at, window_started_at, sends)
  values (v_subject, '-infinity', now(), 0)
  on conflict (subject) do nothing;
  select * into g from beta.send_gates where subject = v_subject for update;
  if g.next_send_at > now() then
    return greatest(1, ceil(extract(epoch from (g.next_send_at - now())))::integer);
  end if;
  if g.window_started_at <= now() - interval '1 hour' then
    g.window_started_at := now();
    g.sends := 0;
  end if;
  if g.sends >= p_per_hour then
    return greatest(1, ceil(extract(epoch from (g.window_started_at + interval '1 hour' - now())))::integer);
  end if;
  update beta.send_gates
     set next_send_at = now() + p_cooldown,
         window_started_at = g.window_started_at,
         sends = g.sends + 1,
         updated_at = now()
   where subject = v_subject;
  return 0;
end;
$$;

create or replace function beta.next_send_at(p_email text) returns timestamptz
language sql stable set search_path = '' as $$
  select greatest(now(), coalesce(
    (select g.next_send_at from beta.send_gates g where g.subject = beta.hmac('send|' || beta.canonical_email(p_email))),
    now()))
$$;

-- Also returns where to send the code: the address the participant registered with.
create or replace function beta.issue_code(p_participant uuid, p_purpose text, p_expires_at timestamptz) returns jsonb
language plpgsql volatile set search_path = '' as $$
declare
  v_id uuid := gen_random_uuid();
  v_code text := beta.new_code();
begin
  update beta.verification_codes
     set invalidated_at = now()
   where participant_id = p_participant and consumed_at is null and invalidated_at is null;
  insert into beta.verification_codes (id, participant_id, purpose, code_hash, expires_at)
  values (v_id, p_participant, p_purpose, beta.hmac('code|' || v_id::text || '|' || v_code), p_expires_at);
  return jsonb_build_object(
    'code_id', v_id,
    'code', v_code,
    'code_expires_at', p_expires_at,
    'send_to', (select p.email from beta.participants p where p.id = p_participant)
  );
end;
$$;

create or replace function beta.release_stale_holds(p_program text) returns void
language sql volatile set search_path = '' as $$
  with released as (
    update beta.participants
       set status = 'expired', slot_no = null, hold_started_at = null, hold_expires_at = null, hold_ip_hash = null
     where program_id = p_program and status = 'pending' and hold_expires_at <= now()
    returning id
  )
  update beta.verification_codes c
     set invalidated_at = now()
    from released r
   where c.participant_id = r.id and c.consumed_at is null and c.invalidated_at is null;
$$;

revoke all on all functions in schema beta from public, anon, authenticated, service_role;

create or replace function public.beta_register(p_program text, p_name text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_name text := beta.clean_name(p_name);
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_canonical text;
  v_ip_hash bytea := beta.hmac('hold|' || coalesce(p_ip, ''));
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_exists boolean;
  v_wait integer;
  v_used integer;
  v_slot integer;
  v_hold_end timestamptz;
  v_code jsonb;
begin
  v_wait := beta.rate_limit('register:ip', p_ip, 10, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_name(v_name) then return beta.err('invalid_name'); end if;
  if not beta.valid_email(v_email) then return beta.err('invalid_email'); end if;
  v_canonical := beta.canonical_email(v_email);

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.prune();
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants
   where program_id = p_program and email_canonical = v_canonical
   for update;
  v_exists := found;

  -- Already confirming: no second place and no second email (resend is its own, gated request).
  if v_exists and v_part.status = 'pending' then
    return beta.code_sent(v_email, 'register', null, v_part.hold_expires_at, v_part.hold_expires_at);
  end if;

  -- Counted after stale holds were released, so every slot_no still set is a live hold or a confirmed place.
  select count(*) into v_used from beta.participants where program_id = p_program and slot_no is not null;
  if v_used >= v_prog.capacity then
    return beta.err('full');
  end if;

  -- At most two unconfirmed holds per client network. Applied to members too, so the answer stays the same.
  select ceil(extract(epoch from (min(x.hold_expires_at) - now())))::integer into v_wait
    from beta.participants x
   where x.program_id = p_program and x.status = 'pending' and x.hold_ip_hash = v_ip_hash
  having count(*) >= 2;
  if v_wait is not null then return beta.err('rate_limited', greatest(v_wait, 1)); end if;

  v_wait := beta.send_gate(v_canonical, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;
  v_wait := beta.rate_limit('send:all', 'all', 500, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;

  v_hold_end := now() + least(v_prog.code_ttl, v_prog.hold_max);

  -- An address that already holds a place gets a sign-in code; the answer is identical to a new registration's.
  if v_exists and v_part.status = 'verified' then
    v_code := beta.issue_code(v_part.id, 'restore', v_hold_end);
    return beta.code_sent(v_email, 'restore', v_code, v_hold_end, v_hold_end);
  end if;

  select s into v_slot
    from generate_series(1, v_prog.capacity) as s
   where not exists (select 1 from beta.participants x where x.program_id = p_program and x.slot_no = s)
   order by s
   limit 1;
  if v_slot is null then return beta.err('full'); end if;

  if v_exists then
    update beta.participants
       set name = v_name, status = 'pending', slot_no = v_slot, hold_started_at = now(),
           hold_expires_at = v_hold_end, hold_ip_hash = v_ip_hash
     where id = v_part.id
    returning * into v_part;
  else
    insert into beta.participants (program_id, name, email, status, slot_no, hold_started_at, hold_expires_at, hold_ip_hash)
    values (p_program, v_name, v_email, 'pending', v_slot, now(), v_hold_end, v_ip_hash)
    returning * into v_part;
  end if;

  v_code := beta.issue_code(v_part.id, 'register', v_hold_end);
  return beta.code_sent(v_email, 'register', v_code, v_hold_end, v_hold_end);
end;
$$;

create or replace function public.beta_resend(p_program text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_canonical text;
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_exists boolean;
  v_wait integer;
  v_hold_end timestamptz;
  v_code jsonb;
begin
  v_wait := beta.rate_limit('resend:ip', p_ip, 20, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_email(v_email) then return beta.err('invalid_email'); end if;
  v_canonical := beta.canonical_email(v_email);

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants
   where program_id = p_program and email_canonical = v_canonical
   for update;
  v_exists := found;

  if v_exists and v_part.status = 'expired' then
    return beta.err('expired');
  end if;

  v_wait := beta.send_gate(v_canonical, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;

  if not v_exists then
    -- Same answer as for an address that holds a place; nothing is sent.
    return beta.code_sent(v_email, 'restore', null, now() + v_prog.code_ttl, null);
  end if;

  v_wait := beta.rate_limit('send:all', 'all', 500, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;

  if v_part.status = 'verified' then
    v_code := beta.issue_code(v_part.id, 'restore', now() + v_prog.code_ttl);
    return beta.code_sent(v_email, 'restore', v_code, now() + v_prog.code_ttl, null);
  end if;

  -- Pending: a new code extends the hold to its expiry, capped at hold_started_at + hold_max.
  v_hold_end := least(now() + v_prog.code_ttl, v_part.hold_started_at + v_prog.hold_max);
  if v_hold_end <= now() then
    return beta.err('expired');
  end if;
  update beta.participants set hold_expires_at = v_hold_end where id = v_part.id;
  v_code := beta.issue_code(v_part.id, 'register', v_hold_end);
  return beta.code_sent(v_email, 'register', v_code, v_hold_end, v_hold_end);
end;
$$;

create or replace function public.beta_restore(p_program text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_canonical text;
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_wait integer;
  v_code jsonb;
begin
  v_wait := beta.rate_limit('restore:ip', p_ip, 10, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_email(v_email) then return beta.err('invalid_email'); end if;
  v_canonical := beta.canonical_email(v_email);

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  v_wait := beta.send_gate(v_canonical, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;

  select * into v_part from beta.participants
   where program_id = p_program and email_canonical = v_canonical and status = 'verified'
   for update;
  if not found then
    -- Same answer whether or not the address holds a place; nothing is sent.
    return beta.code_sent(v_email, 'restore', null, now() + v_prog.code_ttl, null);
  end if;

  v_wait := beta.rate_limit('send:all', 'all', 500, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  v_code := beta.issue_code(v_part.id, 'restore', now() + v_prog.code_ttl);
  return beta.code_sent(v_email, 'restore', v_code, now() + v_prog.code_ttl, null);
end;
$$;

-- A register code that could not be delivered releases the place only when no earlier code of the same hold
-- reached the address; after a delivered code, a failed resend keeps the place (still bounded by hold_max).
create or replace function public.beta_record_delivery(p_code_id uuid, p_delivered boolean) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_participant uuid;
  v_purpose text;
  v_program text;
  v_released boolean;
begin
  select c.participant_id, c.purpose, p.program_id into v_participant, v_purpose, v_program
    from beta.verification_codes c
    join beta.participants p on p.id = c.participant_id
   where c.id = p_code_id;
  if not found then return beta.err('not_found'); end if;
  perform 1 from beta.programs where id = v_program for update;

  if p_delivered then
    update beta.verification_codes set delivered_at = now() where id = p_code_id and delivered_at is null;
    return jsonb_build_object('ok', true, 'released', false);
  end if;

  update beta.verification_codes
     set invalidated_at = now()
   where id = p_code_id and consumed_at is null and invalidated_at is null;
  if v_purpose = 'register' then
    update beta.participants p
       set status = 'expired', slot_no = null, hold_started_at = null, hold_expires_at = null, hold_ip_hash = null
     where p.id = v_participant
       and p.status = 'pending'
       and not exists (
         select 1 from beta.verification_codes c
          where c.participant_id = p.id and c.delivered_at is not null and c.created_at >= p.hold_started_at)
    returning true into v_released;
  end if;
  return jsonb_build_object('ok', true, 'released', coalesce(v_released, false));
end;
$$;

create or replace function public.beta_verify(p_program text, p_email text, p_code text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_canonical text;
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_live beta.verification_codes%rowtype;
  v_last beta.verification_codes%rowtype;
  v_wait integer;
  v_attempts integer;
  v_failures integer;
  v_day_left integer;
  v_token text;
begin
  v_wait := beta.rate_limit('verify:ip', p_ip, 30, interval '10 minutes');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_email(v_email) or p_code is null or p_code !~ '^[0-9]{6}$' then
    return beta.err('invalid_code');
  end if;
  v_canonical := beta.canonical_email(v_email);

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants
   where program_id = p_program and email_canonical = v_canonical
   for update;
  if not found then return beta.err('invalid_code'); end if;
  if v_part.status = 'expired' then return beta.err('expired'); end if;

  select * into v_live from beta.verification_codes
   where participant_id = v_part.id and consumed_at is null and invalidated_at is null
   for update;
  if not found then
    select * into v_last from beta.verification_codes
     where participant_id = v_part.id order by created_at desc limit 1;
    if found and v_last.attempts >= v_prog.max_attempts then return beta.err('too_many_attempts'); end if;
    if found and v_last.consumed_at is null and v_last.expires_at <= now() then return beta.err('code_expired'); end if;
    return beta.err('invalid_code');
  end if;

  if v_live.expires_at <= now() then
    update beta.verification_codes set invalidated_at = now() where id = v_live.id;
    return beta.err('code_expired');
  end if;

  -- Daily budget of wrong codes for this address, across every code it has been sent.
  v_day_left := greatest(1, ceil(extract(epoch from (
    date_bin(interval '1 day', now(), timestamptz '2000-01-01 00:00:00+00') + interval '1 day' - now())))::integer);
  v_failures := beta.rate_peek('verify:fail', v_canonical, interval '1 day');
  if v_failures >= 20 then return beta.err('too_many_attempts', v_day_left); end if;

  if v_live.code_hash is distinct from beta.hmac('code|' || v_live.id::text || '|' || p_code) then
    update beta.verification_codes
       set attempts = attempts + 1,
           invalidated_at = case when attempts + 1 >= v_prog.max_attempts then now() end
     where id = v_live.id
    returning attempts into v_attempts;
    perform beta.rate_limit('verify:fail', v_canonical, 20, interval '1 day');
    if v_failures + 1 >= 20 then return beta.err('too_many_attempts', v_day_left); end if;
    if v_attempts >= v_prog.max_attempts then return beta.err('too_many_attempts'); end if;
    return beta.err('invalid_code') || jsonb_build_object('attempts_left', v_prog.max_attempts - v_attempts);
  end if;

  -- Single use: consumed under the row lock, so a concurrent or repeated submission finds no live code.
  update beta.verification_codes set consumed_at = now() where id = v_live.id;

  if v_live.purpose = 'register' then
    if v_part.status <> 'pending' then return beta.err('invalid_code'); end if;
    update beta.participants
       set status = 'verified', verified_at = now(), hold_started_at = null, hold_expires_at = null, hold_ip_hash = null
     where id = v_part.id;
  elsif v_part.status <> 'verified' then
    return beta.err('invalid_code');
  end if;

  v_token := translate(rtrim(encode(extensions.gen_random_bytes(32), 'base64'), '='), '+/', '-_');
  update beta.participants
     set access_token_hash = extensions.digest(v_token, 'sha256'),
         access_expires_at = now() + v_prog.access_ttl
   where id = v_part.id
  returning * into v_part;

  return jsonb_build_object(
    'ok', true,
    'state', 'verified',
    'already_registered', v_live.purpose = 'restore',
    'access_token', v_token,
    'access_expires_at', v_part.access_expires_at,
    'capacity', v_prog.capacity,
    'participant', jsonb_build_object(
      'name', v_part.name, 'email', v_part.email, 'slot_no', v_part.slot_no, 'verified_at', v_part.verified_at),
    'installer_available', v_prog.installer_object is not null
  );
end;
$$;

notify pgrst, 'reload schema';
