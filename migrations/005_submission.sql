CREATE TABLE IF NOT EXISTS julim.outbound_queue (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    sender text NOT NULL CHECK (octet_length(sender) BETWEEN 3 AND 254),
    recipients text[] NOT NULL CHECK (cardinality(recipients) BETWEEN 1 AND 100),
    raw_message bytea NOT NULL CHECK (octet_length(raw_message) BETWEEN 1 AND 10485760),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (tenant_id, account_id) REFERENCES julim.accounts(tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS outbound_owner ON julim.outbound_queue(tenant_id,account_id);
ALTER TABLE julim.outbound_queue ENABLE ROW LEVEL SECURITY;
ALTER TABLE julim.outbound_queue FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS outbound_scope ON julim.outbound_queue;
CREATE POLICY outbound_scope ON julim.outbound_queue TO julim_runtime
USING (tenant_id = NULLIF(current_setting('julim.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('julim.account_id',true),'')::bigint)
WITH CHECK (tenant_id = NULLIF(current_setting('julim.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('julim.account_id',true),'')::bigint);
GRANT SELECT,INSERT ON julim.outbound_queue TO julim_runtime;
GRANT USAGE ON SEQUENCE julim.outbound_queue_id_seq TO julim_runtime;

-- Serialize submissions per sender, and hold revocation/suspension locks until commit.
CREATE OR REPLACE FUNCTION julim.submission_identity(token text, sender text)
RETURNS TABLE(tenant_id bigint, account_id bigint)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $function$
    SELECT a.tenant_id,a.account_id
    FROM julim.access_tokens t JOIN julim.accounts a USING(tenant_id,account_id)
    WHERE t.token_hash=sha256(convert_to(token,'UTF8')) AND NOT t.revoked
      AND t.expires_at > statement_timestamp() AND a.active AND a.address=sender
      AND octet_length(token)=64 AND token ~ '^[0-9a-f]{64}$'
    FOR UPDATE OF a FOR SHARE OF t
$function$;
REVOKE ALL ON FUNCTION julim.submission_identity(text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION julim.submission_identity(text,text) TO julim_runtime;
CREATE OR REPLACE FUNCTION julim.submission_recipient(recipient text)
RETURNS TABLE(tenant_id bigint,account_id bigint,active boolean)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $function$
    SELECT a.tenant_id,a.account_id,a.active FROM julim.accounts a
    WHERE a.address=recipient FOR SHARE OF a
$function$;
REVOKE ALL ON FUNCTION julim.submission_recipient(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION julim.submission_recipient(text) TO julim_runtime;
INSERT INTO julim.schema_version(version) VALUES(5) ON CONFLICT DO NOTHING;
