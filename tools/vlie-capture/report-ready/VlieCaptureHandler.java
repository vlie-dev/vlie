// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.util.function.Consumer;

import javax.tools.JavaFileObject;

import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;

/**
 * {@link VlieCapture}'s diagnostic handler for javac 26 and later, where
 * {@code report} is final: it applies the lint configuration, holding back a
 * diagnostic whose configuration isn't known yet, and hands the rest to
 * {@code reportReady}.
 */
final class VlieCaptureHandler extends Log.DiagnosticHandler {
    static final boolean REPORT_READY = true;

    private final Log log;
    private final Consumer<JCDiagnostic> seen;
    private final boolean popped;

    /** {@code popped}: the handler is taken off before javac is done. */
    VlieCaptureHandler(Log log, Consumer<JCDiagnostic> seen, boolean popped) {
        log.super();
        this.log = log;
        this.seen = seen;
        this.popped = popped;
    }

    @Override
    protected void reportReady(JCDiagnostic d) {
        seen.accept(d);
        // Public, unlike `prev.reportReady`; applying the lint configuration
        // a second time keeps the diagnostic.
        prev.report(d);
    }

    /** Flush the waiting warnings of the handlers below this one too. */
    @Override
    public void flushLintWaiters() {
        super.flushLintWaiters();
        prev.flushLintWaiters();
    }

    @Override
    protected void addLintWaiter(JavaFileObject file, JCDiagnostic d) {
        if (popped) {
            // Held here, the diagnostic would be lost with the handler.
            seen.accept(d);
            JavaFileObject current = log.useSource(file);
            try {
                prev.report(d);
            } finally {
                log.useSource(current);
            }
        } else {
            super.addLintWaiter(file, d);
        }
    }
}
