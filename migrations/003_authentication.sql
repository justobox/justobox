CREATE TABLE IF NOT EXISTS justobox.access_tokens (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    expires_at timestamptz NOT NULL,
    revoked boolean NOT NULL DEFAULT false,
    token_hash bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts (tenant_id, account_id)
);

-- Match the presented token against protected hashes and return only the
-- active account's identity. A direct runtime query would require hash access.
CREATE OR REPLACE FUNCTION justobox.authenticate(token text)
RETURNS TABLE (tenant_id bigint, account_id bigint)
LANGUAGE sql SECURITY DEFINER
SET search_path = pg_catalog
AS $function$
    SELECT a.tenant_id, a.account_id
    FROM justobox.access_tokens AS t
    JOIN justobox.accounts AS a USING (tenant_id, account_id)
    WHERE t.token_hash = sha256(convert_to(token, 'UTF8'))
      AND t.expires_at > statement_timestamp() AND NOT t.revoked AND a.active
      AND octet_length(token) = 64 AND token ~ '^[0-9a-f]{64}$'
$function$;
REVOKE ALL ON FUNCTION justobox.authenticate(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.authenticate(text) TO justobox_runtime;
INSERT INTO justobox.schema_version (version) VALUES (3) ON CONFLICT DO NOTHING;
