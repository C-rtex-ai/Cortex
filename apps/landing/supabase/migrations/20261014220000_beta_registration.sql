-- Cortex beta registration for the landing page: 15 places, email verification by code, installer access.
--
-- Place (slot) model, per program:
--   reserved  participant.status = 'pending', slot_no set, hold_expires_at in the future. The hold starts when
--             the first code is issued and always ends with the current code: each resend moves it to the new
--             code's expiry, never later than hold_started_at + programs.hold_max.
--   occupied  participant.status = 'verified', slot_no set, no hold. Permanent; only an operator changes it.
--   released  participant.status = 'expired', slot_no null. When the hold passes (applied under the program
--             lock before any place is counted), when the code email cannot be delivered, or by an operator.
-- Every statement that sets or clears slot_no runs while holding the programs row lock (SELECT ... FOR UPDATE),
-- so place decisions are serialised per program. Independently of that, the unique index on (program_id, slot_no)
-- and the slot_no <= capacity trigger make a place beyond the capacity impossible to store.
--
-- Access: the tables live in schema beta, which the Data API does not expose; RLS is enabled with no policies and
-- nothing is granted to anon, authenticated or service_role. The public.beta_* functions are SECURITY DEFINER with
-- an empty search_path and are executable only by service_role (the "beta" Edge Function).
-- Codes are stored as HMAC-SHA256 under a key kept in Vault; access tokens as SHA-256; rate-limit subjects
-- (IP addresses, emails) as HMACs.

create schema if not exists beta;
revoke all on schema beta from public, anon, authenticated, service_role;

-- Input rules, shared by the table constraints and the functions.

create function beta.clean_name(p text) returns text
language sql immutable set search_path = '' as $$
  select btrim(regexp_replace(coalesce(p, ''), '\s+', ' ', 'g'))
$$;

create function beta.valid_name(p text) returns boolean
language sql immutable set search_path = '' as $$
  select p is not null
     and char_length(p) between 1 and 80
     and p = beta.clean_name(p)
     and p !~ '[[:cntrl:]]'
$$;

create function beta.valid_email(p text) returns boolean
language sql immutable set search_path = '' as $$
  select p is not null
     and char_length(p) between 6 and 254
     and p = lower(p)
     and p ~ '^[a-z0-9._%+-]{1,64}@(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$'
     and p !~ '(^\.|\.@|\.\.)'
$$;

-- Tables.

create table beta.programs (
  id text primary key constraint programs_id_valid check (id ~ '^[a-z0-9][a-z0-9-]{0,39}$'),
  capacity integer not null constraint programs_capacity_range check (capacity between 1 and 1000),
  code_ttl interval not null default interval '10 minutes'
    constraint programs_code_ttl_range check (code_ttl between interval '1 minute' and interval '1 hour'),
  hold_max interval not null default interval '30 minutes',
  resend_cooldown interval not null default interval '60 seconds'
    constraint programs_cooldown_range check (resend_cooldown between interval '0 seconds' and interval '1 hour'),
  sends_per_hour integer not null default 5 constraint programs_sends_range check (sends_per_hour between 1 and 50),
  max_attempts integer not null default 5 constraint programs_attempts_range check (max_attempts between 1 and 20),
  access_ttl interval not null default interval '30 days'
    constraint programs_access_ttl_range check (access_ttl between interval '1 hour' and interval '365 days'),
  installer_bucket text,
  installer_object text,
  created_at timestamptz not null default now(),
  constraint programs_hold_range check (hold_max >= code_ttl and hold_max <= interval '24 hours'),
  constraint programs_installer_pair check (installer_object is null or installer_bucket is not null)
);

create table beta.participants (
  id uuid primary key default gen_random_uuid(),
  program_id text not null references beta.programs (id) on delete cascade,
  name text not null constraint participants_name_valid check (beta.valid_name(name)),
  email text not null constraint participants_email_valid check (beta.valid_email(email)),
  status text not null constraint participants_status_valid check (status in ('pending', 'verified', 'expired')),
  slot_no integer constraint participants_slot_positive check (slot_no >= 1),
  hold_started_at timestamptz,
  hold_expires_at timestamptz,
  verified_at timestamptz,
  access_token_hash bytea constraint participants_token_hash_len check (octet_length(access_token_hash) = 32),
  access_expires_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  constraint participants_email_key unique (program_id, email),
  constraint participants_state check (
    (status = 'pending' and slot_no is not null and hold_started_at is not null
      and hold_expires_at > hold_started_at and verified_at is null and access_token_hash is null)
    or (status = 'verified' and slot_no is not null and hold_started_at is null and hold_expires_at is null
      and verified_at is not null)
    or (status = 'expired' and slot_no is null and hold_started_at is null and hold_expires_at is null
      and verified_at is null and access_token_hash is null)
  ),
  constraint participants_token_pair check ((access_token_hash is null) = (access_expires_at is null))
);

create unique index participants_slot_key on beta.participants (program_id, slot_no) where slot_no is not null;
create unique index participants_access_token_key on beta.participants (access_token_hash)
  where access_token_hash is not null;
create index participants_pending_hold on beta.participants (program_id, hold_expires_at) where status = 'pending';
create index participants_expired_updated on beta.participants (updated_at) where status = 'expired';

create table beta.verification_codes (
  id uuid primary key default gen_random_uuid(),
  participant_id uuid not null references beta.participants (id) on delete cascade,
  purpose text not null constraint verification_codes_purpose_valid check (purpose in ('register', 'restore')),
  code_hash bytea not null constraint verification_codes_hash_len check (octet_length(code_hash) = 32),
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  attempts integer not null default 0 constraint verification_codes_attempts_positive check (attempts >= 0),
  delivered_at timestamptz,
  consumed_at timestamptz,
  invalidated_at timestamptz,
  constraint verification_codes_lifetime check (expires_at > created_at),
  constraint verification_codes_final_once check (consumed_at is null or invalidated_at is null)
);

-- At most one live code per participant: issuing a new one invalidates the previous one first.
create unique index verification_codes_one_live on beta.verification_codes (participant_id)
  where consumed_at is null and invalidated_at is null;
create index verification_codes_participant_created on beta.verification_codes (participant_id, created_at desc);
create index verification_codes_created on beta.verification_codes (created_at);

-- Per-email send gate: a cooldown between code emails and a cap per rolling hour. It is keyed by the address
-- whether or not the address is registered, so it behaves the same for members and strangers.
create table beta.send_gates (
  subject bytea primary key,
  next_send_at timestamptz not null,
  window_started_at timestamptz not null,
  sends integer not null constraint send_gates_sends_positive check (sends >= 0),
  updated_at timestamptz not null default now()
);

-- Fixed-window counters (per IP, per email and global).
create table beta.rate_limits (
  bucket text not null,
  subject bytea not null,
  window_start timestamptz not null,
  hits integer not null default 0,
  primary key (bucket, subject, window_start)
);
create index rate_limits_window_start on beta.rate_limits (window_start);

alter table beta.programs enable row level security;
alter table beta.participants enable row level security;
alter table beta.verification_codes enable row level security;
alter table beta.send_gates enable row level security;
alter table beta.rate_limits enable row level security;
revoke all on all tables in schema beta from public, anon, authenticated, service_role;

-- Integrity triggers.

create function beta.participants_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  v_capacity integer;
begin
  if new.slot_no is not null then
    select p.capacity into v_capacity from beta.programs p where p.id = new.program_id;
    if v_capacity is null or new.slot_no > v_capacity then
      raise exception 'beta: slot % is outside the capacity of program %', new.slot_no, new.program_id
        using errcode = 'check_violation';
    end if;
  end if;
  new.updated_at := now();
  return new;
end;
$$;

create trigger participants_guard before insert or update on beta.participants
  for each row execute function beta.participants_guard();

create function beta.programs_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if new.capacity < (select coalesce(max(x.slot_no), 0) from beta.participants x where x.program_id = new.id) then
    raise exception 'beta: capacity % is below a place already in use', new.capacity
      using errcode = 'check_violation';
  end if;
  return new;
end;
$$;

create trigger programs_guard before update of capacity on beta.programs
  for each row execute function beta.programs_guard();

-- Secret for HMACs (codes, rate-limit subjects). Generated in the database; never leaves it.
do $$
begin
  if not exists (select 1 from vault.secrets where name = 'beta_hmac_key') then
    perform vault.create_secret(
      encode(extensions.gen_random_bytes(32), 'hex'),
      'beta_hmac_key',
      'HMAC key for Cortex beta verification codes and rate-limit subjects'
    );
  end if;
end;
$$;

-- Helpers (not callable through the API: schema beta grants no usage).

create function beta.hmac(p_message text) returns bytea
language sql stable set search_path = '' as $$
  select extensions.hmac(
    convert_to(p_message, 'UTF8'),
    decode((select s.decrypted_secret from vault.decrypted_secrets s where s.name = 'beta_hmac_key'), 'hex'),
    'sha256'
  )
$$;

create function beta.err(p_error text, p_retry_after integer default null) returns jsonb
language sql immutable set search_path = '' as $$
  select jsonb_strip_nulls(jsonb_build_object('ok', false, 'error', p_error, 'retry_after', p_retry_after))
$$;

-- Returns 0 when the hit is allowed, otherwise the seconds until the window resets.
create function beta.rate_limit(p_bucket text, p_subject text, p_max integer, p_window interval) returns integer
language plpgsql set search_path = '' as $$
declare
  v_start timestamptz := date_bin(p_window, now(), timestamptz '2000-01-01 00:00:00+00');
  v_hits integer;
begin
  insert into beta.rate_limits as r (bucket, subject, window_start, hits)
  values (p_bucket, beta.hmac('rl|' || p_bucket || '|' || coalesce(p_subject, '')), v_start, 1)
  on conflict (bucket, subject, window_start) do update set hits = r.hits + 1
  returning r.hits into v_hits;
  if v_hits <= p_max then
    return 0;
  end if;
  return greatest(1, ceil(extract(epoch from (v_start + p_window - now())))::integer);
end;
$$;

-- Returns 0 and records a send when an email to p_email may go out now, otherwise the seconds to wait.
create function beta.send_gate(p_email text, p_cooldown interval, p_per_hour integer) returns integer
language plpgsql set search_path = '' as $$
declare
  v_subject bytea := beta.hmac('send|' || p_email);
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

-- When the next email to p_email may go out (read only).
create function beta.next_send_at(p_email text) returns timestamptz
language sql stable set search_path = '' as $$
  select greatest(now(), coalesce(
    (select g.next_send_at from beta.send_gates g where g.subject = beta.hmac('send|' || p_email)),
    now()))
$$;

-- Uniform 6-digit code from the CSPRNG (rejection sampling, no modulo bias).
create function beta.new_code() returns text
language plpgsql volatile set search_path = '' as $$
declare
  v bigint;
begin
  loop
    v := ('x' || encode(extensions.gen_random_bytes(4), 'hex'))::bit(32)::bigint;
    if v < 4294000000 then
      return lpad((v % 1000000)::text, 6, '0');
    end if;
  end loop;
end;
$$;

-- Invalidates any live code of the participant and issues a new one. The plaintext code is returned once, to
-- the Edge Function, which emails it; only its HMAC is stored.
create function beta.issue_code(p_participant uuid, p_purpose text, p_expires_at timestamptz) returns jsonb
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
  return jsonb_build_object('code_id', v_id, 'code', v_code, 'code_expires_at', p_expires_at);
end;
$$;

-- Releases the place of every pending participant whose hold has passed. Call with the program row locked.
create function beta.release_stale_holds(p_program text) returns void
language sql volatile set search_path = '' as $$
  with released as (
    update beta.participants
       set status = 'expired', slot_no = null, hold_started_at = null, hold_expires_at = null
     where program_id = p_program and status = 'pending' and hold_expires_at <= now()
    returning id
  )
  update beta.verification_codes c
     set invalidated_at = now()
    from released r
   where c.participant_id = r.id and c.consumed_at is null and c.invalidated_at is null;
$$;

-- Deletes data nobody needs any more: old counters and gates, finished codes, and registrations that were never
-- confirmed (their place was already released). Runs on registration traffic.
create function beta.prune() returns void
language sql volatile set search_path = '' as $$
  delete from beta.rate_limits where window_start < now() - interval '1 day';
  delete from beta.send_gates where updated_at < now() - interval '1 day' and next_send_at < now();
  delete from beta.verification_codes
   where created_at < now() - interval '1 day'
     and (consumed_at is not null or invalidated_at is not null or expires_at < now());
  delete from beta.participants where status = 'expired' and updated_at < now() - interval '1 day';
$$;

create function beta.code_sent(p_email text, p_purpose text, p_code jsonb, p_code_expires_at timestamptz,
                               p_hold_expires_at timestamptz) returns jsonb
language sql stable set search_path = '' as $$
  select coalesce(p_code, '{}'::jsonb) || jsonb_build_object(
    'ok', true,
    'state', 'code_sent',
    'email', p_email,
    'purpose', p_purpose,
    'code_expires_at', p_code_expires_at,
    'hold_expires_at', p_hold_expires_at,
    'resend_at', beta.next_send_at(p_email)
  )
$$;

revoke all on all functions in schema beta from public, anon, authenticated, service_role;

-- API for the Edge Function (service_role only).

create function public.beta_status(p_program text) returns jsonb
language sql stable security definer set search_path = '' as $$
  select case
    when p.id is null then beta.err('unknown_program')
    else jsonb_build_object(
      'ok', true,
      'capacity', p.capacity,
      'occupied', c.occupied,
      'held', c.held,
      'available', greatest(p.capacity - c.occupied - c.held, 0))
  end
  from (select 1) as one
  left join beta.programs p on p.id = p_program
  left join lateral (
    select count(*) filter (where x.status = 'verified')::integer as occupied,
           count(*) filter (where x.status = 'pending' and x.hold_expires_at > now())::integer as held
      from beta.participants x
     where x.program_id = p.id
  ) c on true
$$;

create function public.beta_register(p_program text, p_name text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_name text := beta.clean_name(p_name);
  v_email text := lower(btrim(coalesce(p_email, '')));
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
  v_wait := beta.rate_limit('register:all', 'all', 300, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_name(v_name) then return beta.err('invalid_name'); end if;
  if not beta.valid_email(v_email) then return beta.err('invalid_email'); end if;

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.prune();
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants where program_id = p_program and email = v_email for update;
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

  v_wait := beta.send_gate(v_email, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;

  -- An address that already holds a place gets a sign-in code; the answer has the same shape as a new one.
  if v_exists and v_part.status = 'verified' then
    v_code := beta.issue_code(v_part.id, 'restore', now() + v_prog.code_ttl);
    return beta.code_sent(v_email, 'restore', v_code, now() + v_prog.code_ttl, null);
  end if;

  select s into v_slot
    from generate_series(1, v_prog.capacity) as s
   where not exists (select 1 from beta.participants x where x.program_id = p_program and x.slot_no = s)
   order by s
   limit 1;
  if v_slot is null then return beta.err('full'); end if;

  v_hold_end := now() + least(v_prog.code_ttl, v_prog.hold_max);
  if v_exists then
    update beta.participants
       set name = v_name, status = 'pending', slot_no = v_slot, hold_started_at = now(), hold_expires_at = v_hold_end
     where id = v_part.id
    returning * into v_part;
  else
    insert into beta.participants (program_id, name, email, status, slot_no, hold_started_at, hold_expires_at)
    values (p_program, v_name, v_email, 'pending', v_slot, now(), v_hold_end)
    returning * into v_part;
  end if;

  v_code := beta.issue_code(v_part.id, 'register', v_hold_end);
  return beta.code_sent(v_email, 'register', v_code, v_hold_end, v_hold_end);
end;
$$;

create function public.beta_resend(p_program text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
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

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants where program_id = p_program and email = v_email for update;
  v_exists := found;

  if v_exists and v_part.status = 'expired' then
    return beta.err('expired');
  end if;

  v_wait := beta.send_gate(v_email, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;

  if not v_exists then
    -- Same answer as for an address that holds a place; nothing is sent.
    return beta.code_sent(v_email, 'restore', null, now() + v_prog.code_ttl, null);
  end if;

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

create function public.beta_restore(p_program text, p_email text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_wait integer;
  v_code jsonb;
begin
  v_wait := beta.rate_limit('restore:ip', p_ip, 10, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_email(v_email) then return beta.err('invalid_email'); end if;

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  v_wait := beta.send_gate(v_email, v_prog.resend_cooldown, v_prog.sends_per_hour);
  if v_wait > 0 then return beta.err('cooldown', v_wait); end if;

  select * into v_part from beta.participants
   where program_id = p_program and email = v_email and status = 'verified'
   for update;
  if not found then
    -- Same answer whether or not the address holds a place; nothing is sent.
    return beta.code_sent(v_email, 'restore', null, now() + v_prog.code_ttl, null);
  end if;

  v_code := beta.issue_code(v_part.id, 'restore', now() + v_prog.code_ttl);
  return beta.code_sent(v_email, 'restore', v_code, now() + v_prog.code_ttl, null);
end;
$$;

-- Called by the Edge Function after trying to email a code. A register code that could not be delivered
-- releases the place at once, so a failed email never keeps a place.
create function public.beta_record_delivery(p_code_id uuid, p_delivered boolean) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_participant uuid;
  v_purpose text;
  v_program text;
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
    update beta.participants
       set status = 'expired', slot_no = null, hold_started_at = null, hold_expires_at = null
     where id = v_participant and status = 'pending';
  end if;
  return jsonb_build_object('ok', true, 'released', v_purpose = 'register');
end;
$$;

create function public.beta_verify(p_program text, p_email text, p_code text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_prog beta.programs%rowtype;
  v_part beta.participants%rowtype;
  v_live beta.verification_codes%rowtype;
  v_last beta.verification_codes%rowtype;
  v_wait integer;
  v_attempts integer;
  v_token text;
begin
  v_wait := beta.rate_limit('verify:ip', p_ip, 30, interval '10 minutes');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  v_wait := beta.rate_limit('verify:all', 'all', 1000, interval '10 minutes');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if not beta.valid_email(v_email) or p_code is null or p_code !~ '^[0-9]{6}$' then
    return beta.err('invalid_code');
  end if;

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  perform beta.release_stale_holds(p_program);

  select * into v_part from beta.participants where program_id = p_program and email = v_email for update;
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

  if v_live.code_hash is distinct from beta.hmac('code|' || v_live.id::text || '|' || p_code) then
    update beta.verification_codes
       set attempts = attempts + 1,
           invalidated_at = case when attempts + 1 >= v_prog.max_attempts then now() end
     where id = v_live.id
    returning attempts into v_attempts;
    if v_attempts >= v_prog.max_attempts then return beta.err('too_many_attempts'); end if;
    return beta.err('invalid_code') || jsonb_build_object('attempts_left', v_prog.max_attempts - v_attempts);
  end if;

  -- Single use: consumed under the row lock, so a concurrent or repeated submission finds no live code.
  update beta.verification_codes set consumed_at = now() where id = v_live.id;

  if v_live.purpose = 'register' then
    if v_part.status <> 'pending' then return beta.err('invalid_code'); end if;
    update beta.participants
       set status = 'verified', verified_at = now(), hold_started_at = null, hold_expires_at = null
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

-- Installer eligibility: a token that hashes to a verified, unexpired participant of this program.
create function public.beta_access(p_program text, p_token text, p_ip text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_wait integer;
  v_part beta.participants%rowtype;
  v_prog beta.programs%rowtype;
begin
  v_wait := beta.rate_limit('access:ip', p_ip, 120, interval '10 minutes');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if p_token is null or p_token !~ '^[A-Za-z0-9_-]{43}$' then return beta.err('unauthorized'); end if;

  select * into v_part from beta.participants
   where program_id = p_program
     and access_token_hash = extensions.digest(p_token, 'sha256')
     and status = 'verified'
     and access_expires_at > now();
  if not found then return beta.err('unauthorized'); end if;
  select * into v_prog from beta.programs where id = p_program;

  return jsonb_build_object(
    'ok', true,
    'capacity', v_prog.capacity,
    'access_expires_at', v_part.access_expires_at,
    'participant', jsonb_build_object(
      'name', v_part.name, 'email', v_part.email, 'slot_no', v_part.slot_no, 'verified_at', v_part.verified_at),
    'installer_available', v_prog.installer_object is not null,
    'installer_bucket', v_prog.installer_bucket,
    'installer_object', v_prog.installer_object
  );
end;
$$;

revoke all on function public.beta_status(text) from public, anon, authenticated;
revoke all on function public.beta_register(text, text, text, text) from public, anon, authenticated;
revoke all on function public.beta_resend(text, text, text) from public, anon, authenticated;
revoke all on function public.beta_restore(text, text, text) from public, anon, authenticated;
revoke all on function public.beta_record_delivery(uuid, boolean) from public, anon, authenticated;
revoke all on function public.beta_verify(text, text, text, text) from public, anon, authenticated;
revoke all on function public.beta_access(text, text, text) from public, anon, authenticated;
grant execute on function public.beta_status(text) to service_role;
grant execute on function public.beta_register(text, text, text, text) to service_role;
grant execute on function public.beta_resend(text, text, text) to service_role;
grant execute on function public.beta_restore(text, text, text) to service_role;
grant execute on function public.beta_record_delivery(uuid, boolean) to service_role;
grant execute on function public.beta_verify(text, text, text, text) to service_role;
grant execute on function public.beta_access(text, text, text) to service_role;

-- The program and its private installer bucket. The installer object is recorded once it is uploaded:
--   update beta.programs set installer_object = '<path in bucket>' where id = 'cortex-beta';
insert into beta.programs (id, capacity, installer_bucket) values ('cortex-beta', 15, 'beta-installers');

insert into storage.buckets (id, name, public, file_size_limit)
values ('beta-installers', 'beta-installers', false, 209715200)
on conflict (id) do nothing;

notify pgrst, 'reload schema';
