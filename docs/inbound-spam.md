# Inline inbound spam checks

Set `JUSTOBOX_RSPAMD_ORIGIN` on the receiving SMTP service to an operator-managed Rspamd worker origin such as `http://rspamd:11333`. The SMTP service must be able to reach it over a private network. The setting is optional and is passed through by Compose.

After receiving SMTP DATA, Justobox sends the original message bytes and the observed SMTP peer IP, HELO, envelope sender and recipients to `POST /checkv2`. Rspamd receives the message headers, body and attachments. Its configured DNS and reputation modules can make external lookups. Keep the scanner endpoint private and review its modules and logging before enabling it.

The lookup is bounded to three seconds. On timeout, transport failure or an invalid response, Justobox commits the message with an unchecked result. On success, it records the score, action and matched rule names per recipient copy. It commits the message and result in the same PostgreSQL transaction before acknowledging SMTP. An action such as reject is recorded as scan metadata. This first check delivers all accepted messages through the existing Inbox path. Junk routing and feedback are future work. Authenticated SMTP submission does not use this inbound check.

Instance dumps include `justobox.inbound_spam_results`. If selecting mailbox tables explicitly, include that table alongside messages to preserve scan results.
