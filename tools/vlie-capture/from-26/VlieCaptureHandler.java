// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import javax.tools.JavaFileObject;

import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;

/**
 * A diagnostic handler of javac's {@link Log} that shows each diagnostic to
 * {@link #seen} and hands it on unchanged, for the javac of JDK 26 and later.
 *
 * <p>There a handler itself applies the lint options. A lint warning in a
 * declaration whose {@code @SuppressWarnings} javac hasn't read yet waits in
 * the topmost handler until {@code Log.flushLintWaiters}, and
 * {@code reportReady} gets what passed.
 */
abstract class VlieCaptureHandler extends Log.DiagnosticHandler {
    private final Log log;
    private final boolean passing;

    /**
     * Puts this handler above {@code log}'s current one.
     *
     * @param passing whether the handler is taken off again before the
     *     compilation ends, so a warning may not wait in it
     */
    VlieCaptureHandler(Log log, boolean passing) {
        log.super();
        this.log = log;
        this.passing = passing;
    }

    /** Sees {@code d} before the handler below does. */
    abstract void seen(JCDiagnostic d);

    @Override
    protected void reportReady(JCDiagnostic d) {
        seen(d);
        prev.report(d);
    }

    /**
     * Javac flushes only the topmost handler, so the warnings that wait in
     * the ones below it are flushed from here.
     */
    @Override
    public void flushLintWaiters() {
        super.flushLintWaiters();
        prev.flushLintWaiters();
    }

    @Override
    protected void addLintWaiter(JavaFileObject source, JCDiagnostic d) {
        if (!passing) {
            super.addLintWaiter(source, d);
            return;
        }
        seen(d);
        // The handler below finds no lint for it either, and lets it wait
        // under the source the log is at.
        JavaFileObject current = log.useSource(source);
        try {
            prev.report(d);
        } finally {
            log.useSource(current);
        }
    }
}
