CREATE TABLE users (
    id          BIGSERIAL PRIMARY KEY,
    telegram_id BIGINT NOT NULL UNIQUE,
    public_id   TEXT NOT NULL UNIQUE,
    nickname    TEXT NOT NULL,
    tag         TEXT NOT NULL,
    bio         TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE UNIQUE INDEX idx_users_nickname_lower ON users (LOWER(nickname));
CREATE UNIQUE INDEX idx_users_tag_lower ON users (LOWER(tag));

CREATE TABLE saved_peers (
    owner_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    peer_id     BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status      TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'mutual')),
    local_alias TEXT,
    created_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (owner_id, peer_id),
    CHECK (owner_id <> peer_id)
);

CREATE INDEX idx_saved_peers_peer ON saved_peers(peer_id);
CREATE INDEX idx_saved_peers_status ON saved_peers(owner_id, status);

CREATE TABLE dialog_sessions (
    id           BIGSERIAL PRIMARY KEY,
    user_a_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    user_b_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    public_token TEXT NOT NULL UNIQUE,
    status       TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'stopped')),
    created_at   TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    closed_at    TIMESTAMP,
    CHECK (user_a_id < user_b_id)
);

CREATE INDEX idx_dialog_sessions_a ON dialog_sessions(user_a_id, status);
CREATE INDEX idx_dialog_sessions_b ON dialog_sessions(user_b_id, status);
CREATE UNIQUE INDEX idx_dialog_sessions_active_pair
    ON dialog_sessions(user_a_id, user_b_id) WHERE status = 'active';

CREATE TABLE matchmaking_queue (
    user_id    BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    joined_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE anon_messages (
    id                   BIGSERIAL PRIMARY KEY,
    dialog_id            BIGINT NOT NULL REFERENCES dialog_sessions(id) ON DELETE CASCADE,
    sender_user_id       BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient_user_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sender_chat_id       BIGINT NOT NULL,
    recipient_chat_id    BIGINT NOT NULL,
    sender_message_id    BIGINT NOT NULL,
    recipient_message_id BIGINT NOT NULL,
    reply_to_message_id  BIGINT,
    body                 TEXT,
    created_at           TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_anon_messages_dialog ON anon_messages(dialog_id, id);
CREATE INDEX idx_anon_messages_sender ON anon_messages(sender_chat_id, sender_message_id);
CREATE INDEX idx_anon_messages_recipient ON anon_messages(recipient_chat_id, recipient_message_id);

CREATE TABLE group_posts (
    id                BIGSERIAL PRIMARY KEY,
    public_id         TEXT NOT NULL UNIQUE,
    author_id         BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    target_chat_id    BIGINT NOT NULL,
    source_chat_id    BIGINT,
    source_message_id BIGINT,
    group_message_id  BIGINT,
    thread_id         BIGINT,
    signature_mode    TEXT NOT NULL CHECK (signature_mode IN ('nick', 'anonymous')),
    body              TEXT,
    status            TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'cancelled')),
    created_at        TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    sent_at           TIMESTAMP
);

CREATE INDEX idx_group_posts_author ON group_posts(author_id, created_at);
CREATE INDEX idx_group_posts_message ON group_posts(target_chat_id, group_message_id);

CREATE TABLE dm_links (
    token          TEXT PRIMARY KEY,
    sender_id      BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient_id   BIGINT REFERENCES users(id) ON DELETE CASCADE,
    group_post_id  BIGINT REFERENCES group_posts(id) ON DELETE SET NULL,
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'used', 'revoked')),
    created_at     TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_dm_links_sender ON dm_links(sender_id, status);

CREATE TABLE blocks (
    blocker_id  BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id  BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (blocker_id, blocked_id),
    CHECK (blocker_id <> blocked_id)
);

CREATE INDEX idx_blocks_blocked ON blocks(blocked_id);

CREATE TABLE banned_users (
    user_id    BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE reports (
    id             BIGSERIAL PRIMARY KEY,
    reporter_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    target_user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    group_post_id  BIGINT REFERENCES group_posts(id) ON DELETE CASCADE,
    reason         TEXT NOT NULL,
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    created_at     TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK (target_user_id IS NOT NULL OR group_post_id IS NOT NULL)
);

CREATE INDEX idx_reports_status ON reports(status, created_at);
CREATE INDEX idx_reports_target ON reports(target_user_id, status);
