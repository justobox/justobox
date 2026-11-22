"""Database backup and scoped-read helpers shared by mailbox acceptance cases."""


def backup(stack):
    return stack.compose(
        "exec",
        "-T",
        "db",
        "pg_dump",
        "-U",
        "julim_bootstrap",
        "-d",
        "julim",
        "--data-only",
        "--table=julim.accounts",
        "--table=julim.messages",
        "--table=julim.messages_id_seq",
        capture=True,
    )


def restore(stack, archive):
    stack.compose(
        "exec",
        "-T",
        "db",
        "psql",
        "-U",
        "julim_bootstrap",
        "-d",
        "julim",
        "-v",
        "ON_ERROR_STOP=1",
        "--single-transaction",
        input=archive,
    )


def first_message(stack):
    result = stack.sql(
        "SET ROLE julim_runtime; SET julim.tenant_id = '1'; SET julim.account_id = '1'; "
        "SELECT id, tenant_id, account_id, encode(raw_message,'hex') "
        "FROM julim.messages WHERE tenant_id = 1 AND account_id = 1"
    )
    return "\n".join(line for line in result.splitlines() if "|" in line)
