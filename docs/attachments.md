# Mail attachments

Configure RustFS or an external S3-compatible private bucket using the [local storage setup](../README.md#local-s3-storage) or the [Ansible storage configuration](../ansible/README.md#object-storage). The HTTP service needs bucket-scoped list, read, write, and delete access. The store must support conditional creation with `If-None-Match: *` and byte ranges. Run `storage-check` before using the bucket.

## Compose

Select or drop files into **Message attachments**. The composer accepts up to ten files and limits each file to 25 MB across all attachments in a message. The complete MIME message must also fit the inbox MIME reader's bounds. Review the error shown by Send if the combination of files and message text is too large. **Remove** excludes a file from the message. **Undo remove** or **Ctrl+Z** restores the last removed file while focus is in the attachment controls. Text fields retain their standard edit undo.

Uploads expire one hour after staging. A successful send immediately expires the uploads removed from that composition and clears its undo history. The background maintenance pass permanently deletes unused objects after a short grace period for in-flight uploads. Expiring or removing a staged upload does not delete a file already included in a sent message. Open the message in Sent to download its files.

The service reserves uploads against an account's staging quota and verifies stored bytes before returning an attachment ID. Send checks ownership, size, expiry, and integrity. It pins the ordered file references for the lifetime of the Sent copy and commits those references with the send. The external queue keeps the exact MIME accepted at Send so SMTP retries can proceed during an object-store outage. Local recipient copies are eligible for the same object storage as received mail.

## Received mail

SMTP acknowledges delivery after PostgreSQL commits the original message. The HTTP service's background maintenance pass copies newly accepted mail whose attachments pass the existing bounded MIME reader into S3, verifies its size and digest, and records the object reference before releasing the inline bytes. If object storage is unavailable during that pass, PostgreSQL keeps the original and the service retries. Earlier messages and MIME outside the reader's supported limits continue using inline storage.

Archived messages depend on their private S3 objects for body reads and downloads. Keep both stores in the same backup and recovery plan. Stop the HTTP service during a coordinated backup or restore to pause message archiving. Verify the referenced objects are readable before bringing the restored service back online. When switching providers or buckets, copy the existing objects under the same keys before changing the endpoint. Keep a lifecycle rule from expiring the `mailbox/` objects while their mailbox rows exist.
