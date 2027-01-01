CREATE TABLE IF NOT EXISTS justobox.account_invites (
    tenant_id bigint NOT NULL,
    issuer_id bigint NOT NULL,
    email text NOT NULL CHECK (octet_length(email) BETWEEN 3 AND 254),
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (tenant_id, email),
    FOREIGN KEY (tenant_id, issuer_id) REFERENCES justobox.accounts (tenant_id, account_id)
);

-- These functions enforce administrator and invite-token permissions without
-- granting the HTTP runtime direct access to invites or account credentials.
CREATE OR REPLACE FUNCTION justobox.invite_admin_tenant(session_token text)
RETURNS bigint LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT a.tenant_id FROM justobox.session_identity(session_token) i
    JOIN justobox.accounts a USING (tenant_id, account_id)
    WHERE a.active AND a.is_instance_admin;
$fn$;
REVOKE ALL ON FUNCTION justobox.invite_admin_tenant(text) FROM PUBLIC;

CREATE OR REPLACE FUNCTION justobox.invite_accounts(session_token text, page_limit integer)
RETURNS TABLE(email text, active boolean, administrator boolean)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT a.address, a.active, a.is_instance_admin
    FROM justobox.accounts a
    WHERE a.tenant_id = justobox.invite_admin_tenant(session_token)
    ORDER BY a.address
    LIMIT greatest(0, least(page_limit, 200));
$fn$;

CREATE OR REPLACE FUNCTION justobox.issue_account_invite(
    session_token text, fixed_email text, invite_token text, lifetime_seconds integer, pending_limit integer
)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE issuer record;
BEGIN
    SELECT a.tenant_id, a.account_id INTO issuer
    FROM justobox.session_identity(session_token) i JOIN justobox.accounts a USING (tenant_id, account_id)
    WHERE a.active AND a.is_instance_admin FOR SHARE OF a;
    IF NOT FOUND THEN RETURN 'forbidden'; END IF;

    -- Serialize only issuance so replacing a pending address and applying the
    -- quota cannot race. Redemption takes a row lock on the chosen invite.
    LOCK TABLE justobox.account_invites IN SHARE ROW EXCLUSIVE MODE;
    DELETE FROM justobox.account_invites
    WHERE tenant_id = issuer.tenant_id AND expires_at <= statement_timestamp();
    IF EXISTS (SELECT 1 FROM justobox.accounts a WHERE a.tenant_id = issuer.tenant_id AND a.address = fixed_email) THEN RETURN 'exists'; END IF;
    IF NOT EXISTS (SELECT 1 FROM justobox.account_invites WHERE tenant_id = issuer.tenant_id AND email = fixed_email)
        AND (SELECT count(*) FROM justobox.account_invites WHERE tenant_id = issuer.tenant_id) >= pending_limit
        THEN RETURN 'limit'; END IF;

    INSERT INTO justobox.account_invites(tenant_id,issuer_id,email,token_hash,expires_at)
    VALUES (issuer.tenant_id,issuer.account_id,fixed_email,sha256(convert_to(invite_token,'UTF8')),
            statement_timestamp()+make_interval(secs=>lifetime_seconds))
    ON CONFLICT (tenant_id,email) DO UPDATE SET issuer_id=excluded.issuer_id,
        token_hash=excluded.token_hash, expires_at=excluded.expires_at;
    RETURN 'issued';
END $fn$;

CREATE OR REPLACE FUNCTION justobox.account_invite_email(invite_token text)
RETURNS text LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT i.email FROM justobox.account_invites i
    JOIN justobox.accounts a ON a.tenant_id=i.tenant_id AND a.account_id=i.issuer_id
    WHERE i.token_hash=sha256(convert_to(invite_token,'UTF8')) AND i.expires_at > statement_timestamp()
      AND a.active AND a.is_instance_admin;
$fn$;

CREATE OR REPLACE FUNCTION justobox.redeem_account_invite(invite_token text, phc text)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE invite justobox.account_invites; new_account bigint; new_identity bigint;
BEGIN
    -- Take the same table locks in issuer-revalidation order on all redemption
    -- paths. Account IDs are allocated under the accounts write lock.
    IF justobox.account_invite_email(invite_token) IS NULL THEN RETURN NULL; END IF;
    LOCK TABLE justobox.accounts IN SHARE ROW EXCLUSIVE MODE;
    LOCK TABLE justobox.account_invites IN ROW EXCLUSIVE MODE;
    SELECT i.* INTO invite FROM justobox.account_invites i
    JOIN justobox.accounts a ON a.tenant_id=i.tenant_id AND a.account_id=i.issuer_id
    WHERE i.token_hash=sha256(convert_to(invite_token,'UTF8')) AND i.expires_at > statement_timestamp()
      AND a.active AND a.is_instance_admin FOR UPDATE OF i;
    IF NOT FOUND THEN RETURN NULL; END IF;

    SELECT coalesce(max(account_id),0)+1 INTO new_account FROM justobox.accounts WHERE tenant_id=invite.tenant_id;
    INSERT INTO justobox.accounts(tenant_id,account_id,address)
    VALUES (invite.tenant_id,new_account,invite.email)
    ON CONFLICT (address) DO NOTHING;
    IF NOT FOUND THEN RETURN NULL; END IF;
    INSERT INTO justobox.auth_identities(tenant_id,account_id,method,subject)
    VALUES (invite.tenant_id,new_account,'password',invite.email) RETURNING id INTO new_identity;
    INSERT INTO justobox.password_credentials(identity_id,password_hash) VALUES (new_identity,phc);
    DELETE FROM justobox.account_invites WHERE tenant_id=invite.tenant_id AND email=invite.email;
    RETURN invite.email;
END $fn$;

REVOKE ALL ON FUNCTION justobox.invite_accounts(text,integer),
    justobox.issue_account_invite(text,text,text,integer,integer),
    justobox.account_invite_email(text),justobox.redeem_account_invite(text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.invite_admin_tenant(text),justobox.invite_accounts(text,integer),
    justobox.issue_account_invite(text,text,text,integer,integer),
    justobox.account_invite_email(text),justobox.redeem_account_invite(text,text) TO justobox_runtime;
INSERT INTO justobox.schema_version(version) VALUES(20) ON CONFLICT DO NOTHING;
