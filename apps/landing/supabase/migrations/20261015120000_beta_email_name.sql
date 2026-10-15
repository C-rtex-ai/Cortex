-- The verification email greets the participant by name (EmailJS template variable `name`), so an issued code
-- also carries the stored name. Like code, code_id and send_to it is for the Edge Function only and never reaches
-- the browser. A member's code is greeted with the name they registered with, not one typed in a later request.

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
    'code_expires_at', p_expires_at
  ) || (select jsonb_build_object('send_to', p.email, 'send_name', p.name)
          from beta.participants p where p.id = p_participant);
end;
$$;

revoke all on function beta.issue_code(uuid, text, timestamptz) from public, anon, authenticated, service_role;
