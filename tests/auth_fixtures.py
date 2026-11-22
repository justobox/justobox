"""Authentication HTTP fixtures; credentials stay out of URLs and command arguments."""

import hashlib
import json
import secrets
from contextlib import contextmanager
import urllib.error
import urllib.request

from fixtures import ComposeStack


def authenticated_accounts(test):
    stack = ComposeStack()
    test.addClassCleanup(stack.close)
    stack.start()
    stack.sql(
        "INSERT INTO julim.accounts VALUES (1,1,'one@example.test',true), "
        "(1,2,'two@example.test',true), (2,1,'other@example.test',true)"
    )
    return stack, AccountClient(stack)


class AccountClient:
    def __init__(self, stack):
        self.stack = stack
        port = stack.compose("port", "app", "8080", capture=True).strip().rsplit(":", 1)[1]
        self.url = f"http://127.0.0.1:{port}/account"

    def provision(self, tenant, account):
        token = secrets.token_hex(32)
        digest = hashlib.sha256(token.encode("ascii")).hexdigest()
        self.stack.sql(
            "INSERT INTO julim.access_tokens (token_hash,tenant_id,account_id,expires_at) "
            f"VALUES (decode('{digest}','hex'),{tenant},{account},now()+interval '1 hour')"
        )
        return token

    def request(self, token=None, headers=None):
        headers = dict(headers or {})
        if token is not None:
            headers["Authorization"] = f"Bearer {token}"
        request = urllib.request.Request(self.url, headers=headers)
        try:
            response = urllib.request.urlopen(request, timeout=10)
        except urllib.error.HTTPError as error:
            response = error
        with response:
            return response.status, response.read().decode(), response.headers

    def identity(self, token):
        status, body, headers = self.request(token)
        assert status == 200, (status, body)
        assert headers["Content-Type"] == "application/json"
        assert headers["Cache-Control"] == "no-store"
        return json.loads(body)

    def expire(self, token):
        self._change_token(token, "expires_at = now() - interval '1 second'")

    def revoke(self, token):
        self._change_token(token, "revoked = true")

    def _change_token(self, token, assignment):
        digest = hashlib.sha256(token.encode("ascii")).hexdigest()
        self.stack.sql(
            f"UPDATE julim.access_tokens SET {assignment} "
            f"WHERE token_hash = decode('{digest}','hex')"
        )

    @contextmanager
    def suspended(self, tenant, account):
        scope = f"WHERE tenant_id={tenant} AND account_id={account}"
        self.stack.sql(f"UPDATE julim.accounts SET active=false {scope}")
        try:
            yield
        finally:
            self.stack.sql(f"UPDATE julim.accounts SET active=true {scope}")

    @contextmanager
    def database_unavailable(self):
        self.stack.compose("stop", "db")
        try:
            yield
        finally:
            self.stack.compose("start", "db")
            self.stack.wait_until_readiness_is(200)

    def after_app_restart(self):
        self.stack.replace_container("app")
        return AccountClient(self.stack)

    def runtime_credential_privileges(self):
        return self.stack.sql(
            "SELECT has_table_privilege('julim_runtime','julim.access_tokens','SELECT'), "
            "has_table_privilege('julim_runtime','julim.access_tokens','INSERT'), "
            "has_table_privilege('julim_runtime','julim.access_tokens','UPDATE'), "
            "has_table_privilege('julim_runtime','julim.access_tokens','DELETE'), "
            "EXISTS (SELECT 1 FROM pg_proc p, aclexplode(p.proacl) acl "
            "WHERE p.oid='julim.authenticate(text)'::regprocedure "
            "AND acl.grantee=0 AND acl.privilege_type='EXECUTE')"
        ).strip()
