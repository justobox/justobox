"""Account authentication acceptance cases on an isolated disposable database."""

import secrets
import unittest

from auth_fixtures import authenticated_accounts


class AccountAuthentication(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.stack, cls.client = authenticated_accounts(cls)

    def test_when_credentials_are_valid_identity_comes_only_from_their_account(self):
        for tenant, account in [(1, 1), (1, 2), (2, 1)]:
            with self.subTest(tenant=tenant, account=account):
                token = self.client.provision(tenant, account)
                self.assertEqual(
                    self.client.identity(token),
                    {"tenantId": str(tenant), "accountId": str(account)},
                )

    def test_when_credentials_are_missing_unknown_expired_or_revoked_access_is_denied(self):
        expired = self.client.provision(1, 1)
        revoked = self.client.provision(1, 1)
        self.client.expire(expired)
        self.client.revoke(revoked)
        for token in [None, secrets.token_hex(32), expired, revoked]:
            with self.subTest(condition="denied credential"):
                status, body, headers = self.client.request(token)
                self.assertEqual((status, body), (401, "unauthorized\n"))
                self.assertEqual(headers["WWW-Authenticate"], "Bearer")

    def test_when_an_account_is_suspended_an_existing_token_immediately_stops_working(self):
        token = self.client.provision(1, 2)
        self.client.identity(token)
        with self.client.suspended(1, 2):
            self.assertEqual(self.client.request(token)[0], 401)

    def test_when_a_token_is_revoked_after_use_the_next_request_is_denied(self):
        token = self.client.provision(1, 1)
        self.client.identity(token)
        self.client.revoke(token)
        self.assertEqual(self.client.request(token)[0], 401)

    def test_when_caller_supplies_another_account_identity_the_credential_scope_wins(self):
        token = self.client.provision(1, 1)
        status, body, _ = self.client.request(token, {"X-Tenant-Id": "2", "X-Account-Id": "2"})
        self.assertEqual(status, 200)
        self.assertEqual(body, '{"tenantId":"1","accountId":"1"}\n')

    def test_when_the_app_restarts_credentials_remain_valid(self):
        token = self.client.provision(1, 1)
        self.client = self.client.after_app_restart()
        self.client.identity(token)

    def test_when_runtime_attempts_to_read_or_manage_credentials_privileges_deny_it(self):
        self.assertEqual(self.client.runtime_credential_privileges(), "f|f|f|f|f")

    def test_when_database_is_unavailable_identity_fails_closed_and_recovers(self):
        token = self.client.provision(1, 1)
        with self.client.database_unavailable():
            self.assertEqual(self.client.request(token)[:2], (503, "unavailable\n"))
        self.client.identity(token)
