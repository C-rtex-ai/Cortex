-- Beta feedback: what testers send from the desktop app (Send Feedback, and the reminder on later launches).
-- beta.feedback lives in the private beta schema, with RLS on and no grants to anon, authenticated or service_role.
-- The only way in is public.beta_submit_feedback: it checks the participant's access token the way beta_access does
-- (same hashed token, same expiry rule), applies the rate limits and inserts the row in the same transaction.
-- Feedback is kept with its participant; nothing answers with the participant's id.

create table beta.feedback (
  id uuid primary key default gen_random_uuid(),
  participant_id uuid not null references beta.participants (id) on delete cascade,
  category text not null constraint feedback_category_valid
    check (category in ('bug', 'experience', 'feature_request', 'other')),
  message text not null constraint feedback_message_valid check (char_length(message) between 1 and 4000),
  app_version text not null constraint feedback_app_version_valid
    check (char_length(app_version) <= 64 and app_version ~ '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'),
  platform text not null constraint feedback_platform_valid
    check (platform in ('windows', 'macos', 'linux', 'other')),
  status text not null default 'new' constraint feedback_status_valid
    check (status in ('new', 'reviewing', 'planned', 'resolved', 'wont_fix')),
  created_at timestamptz not null default now()
);

create index feedback_participant_created_idx on beta.feedback (participant_id, created_at);

alter table beta.feedback enable row level security;
revoke all on beta.feedback from public, anon, authenticated, service_role;

-- Inputs are checked here as well as by the Edge Function, so a refusal is a clear error code and not a constraint
-- violation. The message is trimmed before it is stored. Limits: 10 accepted entries per participant per hour, and
-- 60 attempts per client address per hour (counted before the token is checked, like beta_access).
create function public.beta_submit_feedback(
  p_program text, p_token text, p_category text, p_message text, p_app_version text, p_platform text, p_ip text
) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_wait integer;
  v_part beta.participants%rowtype;
  v_message text := btrim(p_message);
begin
  v_wait := beta.rate_limit('feedback:ip', p_ip, 60, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;
  if p_token is null or p_token !~ '^[A-Za-z0-9_-]{43}$' then return beta.err('unauthorized'); end if;

  if p_category not in ('bug', 'experience', 'feature_request', 'other')
     or char_length(v_message) not between 1 and 4000
     or char_length(p_app_version) > 64
     or p_app_version !~ '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
     or p_platform not in ('windows', 'macos', 'linux', 'other') then
    return beta.err('invalid_request');
  end if;

  -- An expired or revoked token is refused exactly like an unknown one.
  select * into v_part from beta.participants
   where program_id = p_program
     and access_token_hash = extensions.digest(p_token, 'sha256')
     and status = 'verified'
     and access_expires_at > now();
  if not found then return beta.err('unauthorized'); end if;

  v_wait := beta.rate_limit('feedback:participant', v_part.id::text, 10, interval '1 hour');
  if v_wait > 0 then return beta.err('rate_limited', v_wait); end if;

  insert into beta.feedback (participant_id, category, message, app_version, platform)
  values (v_part.id, p_category, v_message, p_app_version, p_platform);

  return jsonb_build_object('ok', true);
end;
$$;

revoke all on function public.beta_submit_feedback(text, text, text, text, text, text, text)
  from public, anon, authenticated;
grant execute on function public.beta_submit_feedback(text, text, text, text, text, text, text) to service_role;
