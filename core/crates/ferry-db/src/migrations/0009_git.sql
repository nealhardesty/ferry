-- Migration 9: what repositories need that schema 1 did not foresee
-- (SPEC §11).
--
-- Additive only: new columns, all of them NULL for what exists.
--
--   * `repo.user_name`           who a repository's own token belongs to.
--                                A name, not a secret; the token is in the
--                                secret store under `secret_ref`.
--   * `repo.pinned_certificate`  the SHA-256 fingerprint of a home server's
--                                own certificate, once the user accepted it
--                                (SPEC §8.7), as 64 hex digits.
--   * `account.commit_email`     the address the service gives for commits,
--                                which keeps the real one private: the
--                                default identity (SPEC §11.1).
--   * `notice.repo_id`           the repository a notice is about. The kind
--                                is `repo_attention`. No reference, as for
--                                connections and vaults.

ALTER TABLE repo    ADD COLUMN user_name TEXT;
ALTER TABLE repo    ADD COLUMN pinned_certificate TEXT;
ALTER TABLE account ADD COLUMN commit_email TEXT;
ALTER TABLE notice  ADD COLUMN repo_id INTEGER;
