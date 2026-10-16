-- Installer metadata for the beta download panel (follows 20261014220000, 20261014233000 and 20261015120000).
--
-- A verified tester sees the version, file name, size and SHA-256 of the installer before downloading it. The
-- metadata is recorded together with the object path by public.beta_publish_installer, after the file has been
-- uploaded to the program's private bucket; the size is read from storage, never typed. The page receives only
-- public.beta_access's "installer" object (through the Edge Function's allow-list); the bucket and object path stay
-- on the server, where they are needed to sign the 120 s download URL.
--
-- Publishing (SQL editor or any service_role client), after uploading the file at <object>:
--   select public.beta_publish_installer('cortex-beta', '<object>', '<version>', '<sha256>');
-- Withdrawing it again:
--   select public.beta_unpublish_installer('cortex-beta');
-- This replaces the manual "update beta.programs set installer_object = ..." step of 20261014220000.

alter table beta.programs
  add column installer_version text
    constraint programs_installer_version_valid check (installer_version ~ '^[0-9]+\.[0-9]+\.[0-9]+$'),
  add column installer_size bigint
    constraint programs_installer_size_range check (installer_size between 1 and 209715200),
  add column installer_sha256 text
    constraint programs_installer_sha256_valid check (installer_sha256 ~ '^[0-9a-f]{64}$'),
  add column installer_published_at timestamptz;

-- The four are recorded together, and only for a recorded object (an object may still be set without them).
alter table beta.programs
  add constraint programs_installer_metadata check (
    (installer_version is null and installer_size is null and installer_sha256 is null
      and installer_published_at is null)
    or (installer_version is not null and installer_size is not null and installer_sha256 is not null
      and installer_published_at is not null and installer_object is not null)
  );

-- Installer eligibility: a token that hashes to a verified, unexpired participant of this program.
-- Same checks as in 20261014220000; adds "installer" (null until an installer is published with its metadata).
-- installer_bucket and installer_object are for the Edge Function only, which never forwards them to the browser.
create or replace function public.beta_access(p_program text, p_token text, p_ip text) returns jsonb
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
    'installer_object', v_prog.installer_object,
    'installer', case
      when v_prog.installer_object is not null and v_prog.installer_published_at is not null then
        jsonb_build_object(
          'version', v_prog.installer_version,
          'file_name', regexp_replace(v_prog.installer_object, '^.*/', ''),
          'size_bytes', v_prog.installer_size,
          'sha256', v_prog.installer_sha256,
          'published_at', v_prog.installer_published_at)
    end
  );
end;
$$;

-- Records an uploaded installer as the program's download. The object must already be in the program's bucket;
-- its size comes from storage.objects. Inputs are checked here as well as by the table constraints, so a refusal
-- is a clear error code instead of a constraint violation:
--   p_object   path inside the bucket: segments of [A-Za-z0-9._-], no leading slash, no "..", ends with .exe,
--              at most 200 characters
--   p_version  <major>.<minor>.<patch>
--   p_sha256   64 hex digits (stored lowercase)
create function public.beta_publish_installer(p_program text, p_object text, p_version text, p_sha256 text)
returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
declare
  v_prog beta.programs%rowtype;
  v_sha text := lower(p_sha256);
  v_size_text text;
  v_size bigint;
begin
  if p_object is null
     or char_length(p_object) > 200
     or p_object !~ '^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$'
     or position('..' in p_object) > 0
     or p_object !~ '\.exe$' then
    return beta.err('invalid_request') || jsonb_build_object('field', 'object');
  end if;
  if p_version is null or p_version !~ '^[0-9]+\.[0-9]+\.[0-9]+$' then
    return beta.err('invalid_request') || jsonb_build_object('field', 'version');
  end if;
  if v_sha is null or v_sha !~ '^[0-9a-f]{64}$' then
    return beta.err('invalid_request') || jsonb_build_object('field', 'sha256');
  end if;

  select * into v_prog from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  -- A program without a bucket has nowhere the object could be.
  if v_prog.installer_bucket is null then return beta.err('object_not_found'); end if;

  select o.metadata->>'size' into v_size_text
    from storage.objects o
   where o.bucket_id = v_prog.installer_bucket and o.name = p_object;
  if not found then return beta.err('object_not_found'); end if;
  if v_size_text is null or v_size_text !~ '^[0-9]{1,15}$' then return beta.err('invalid_size'); end if;
  v_size := v_size_text::bigint;
  if v_size < 1 or v_size > 209715200 then return beta.err('invalid_size'); end if;

  update beta.programs
     set installer_object = p_object,
         installer_version = p_version,
         installer_size = v_size,
         installer_sha256 = v_sha,
         installer_published_at = now()
   where id = p_program;

  return jsonb_build_object('ok', true, 'version', p_version, 'object', p_object, 'size_bytes', v_size);
end;
$$;

-- Withdraws the program's installer: the page shows it as not published and /download refuses.
-- The file itself stays in the bucket; delete it in the dashboard if it should go too.
create function public.beta_unpublish_installer(p_program text) returns jsonb
language plpgsql volatile security definer set search_path = '' as $$
begin
  perform 1 from beta.programs where id = p_program for update;
  if not found then return beta.err('unknown_program'); end if;
  update beta.programs
     set installer_object = null,
         installer_version = null,
         installer_size = null,
         installer_sha256 = null,
         installer_published_at = null
   where id = p_program;
  return jsonb_build_object('ok', true);
end;
$$;

revoke all on function public.beta_access(text, text, text) from public, anon, authenticated;
revoke all on function public.beta_publish_installer(text, text, text, text) from public, anon, authenticated;
revoke all on function public.beta_unpublish_installer(text) from public, anon, authenticated;
grant execute on function public.beta_access(text, text, text) to service_role;
grant execute on function public.beta_publish_installer(text, text, text, text) to service_role;
grant execute on function public.beta_unpublish_installer(text) to service_role;

notify pgrst, 'reload schema';
