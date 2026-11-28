CREATE TABLE IF NOT EXISTS justobox.outbound_queue (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    sender text NOT NULL CHECK (octet_length(sender) BETWEEN 3 AND 254),
    recipients text[] NOT NULL CHECK (cardinality(recipients) BETWEEN 1 AND 100),
    raw_message bytea NOT NULL CHECK (octet_length(raw_message) BETWEEN 1 AND 10485760),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts(tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS outbound_owner ON justobox.outbound_queue(tenant_id,account_id);
ALTER TABLE justobox.outbound_queue ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.outbound_queue FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS outbound_scope ON justobox.outbound_queue;
CREATE POLICY outbound_scope ON justobox.outbound_queue TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint)
WITH CHECK (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint);
GRANT SELECT,INSERT ON justobox.outbound_queue TO justobox_runtime;
GRANT USAGE ON SEQUENCE justobox.outbound_queue_id_seq TO justobox_runtime;

-- Serialize submissions per sender, and hold revocation/suspension locks until commit.
CREATE OR REPLACE FUNCTION justobox.submission_identity(token text, sender text)
RETURNS TABLE(tenant_id bigint, account_id bigint)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $function$
    SELECT a.tenant_id,a.account_id
    FROM justobox.access_tokens t JOIN justobox.accounts a USING(tenant_id,account_id)
    WHERE t.token_hash=sha256(convert_to(token,'UTF8')) AND NOT t.revoked
      AND t.expires_at > statement_timestamp() AND a.active AND a.address=sender
      AND octet_length(token)=64 AND token ~ '^[0-9a-f]{64}$'
    FOR UPDATE OF a FOR SHARE OF t
$function$;
REVOKE ALL ON FUNCTION justobox.submission_identity(text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.submission_identity(text,text) TO justobox_runtime;
CREATE OR REPLACE FUNCTION justobox.submission_recipient(recipient text)
RETURNS TABLE(tenant_id bigint,account_id bigint,active boolean)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $function$
    SELECT a.tenant_id,a.account_id,a.active FROM justobox.accounts a
    WHERE a.address=recipient FOR SHARE OF a
$function$;
REVOKE ALL ON FUNCTION justobox.submission_recipient(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.submission_recipient(text) TO justobox_runtime;
INSERT INTO justobox.schema_version(version) VALUES(5) ON CONFLICT DO NOTHING;
