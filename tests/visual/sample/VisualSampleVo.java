package com.example.visual.baseline.domain;

import java.io.Serializable;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Visual baseline sample entity.
 *
 * <p>Deterministic content for side-by-side UI review. The shape mirrors a
 * typical IDEA Java DTO: package, foldable imports, Javadoc, annotations,
 * class declaration, fields, numeric literals, and methods.</p>
 */
@SuppressWarnings("serial")
public class VisualSampleVo implements Serializable {
    private static final long serialVersionUID = 20260105L;

    /** Session identifier. */
    private Long sessionId;

    /** User message identifier. */
    private Long userMessageId;

    /** Assistant message identifier. */
    private Long assistantMessageId;

    /** Trace identifier. */
    private String traceId;

    /** Retry count for the sample payload. */
    private int retryCount = 3;

    /** Timeout in milliseconds. */
    private long timeoutMs = 15_000L;

    /** Sample ratio between 0 and 1. */
    private double ratio = 0.75d;

    /** Builds a deterministic summary line for display. */
    public String summary() {
        List<String> parts = new ArrayList<>();
        parts.add("session=" + sessionId);
        parts.add("user=" + userMessageId);
        parts.add("assistant=" + assistantMessageId);
        parts.add("trace=" + traceId);
        parts.add("retries=" + retryCount);
        return String.join(", ", parts);
    }

    /** Returns whether the sample carries a trace identifier. */
    public boolean hasTrace() {
        return traceId != null && !traceId.isEmpty();
    }

    /** Returns a copy stamped with a deterministic creation instant. */
    public VisualSampleVo withTimestamp(Instant createdAt) {
        Objects.requireNonNull(createdAt, "createdAt");
        this.timeoutMs = 15_000L + createdAt.getEpochSecond() % 60L;
        return this;
    }

    /** Returns the sample metadata map for preview rendering. */
    public Map<String, Object> metadata() {
        return Map.of(
            "sessionId", sessionId,
            "traceId", traceId,
            "retryCount", retryCount,
            "timeoutMs", timeoutMs,
            "ratio", ratio
        );
    }
}
