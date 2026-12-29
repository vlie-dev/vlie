// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.util.function.Consumer;

import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;

/**
 * {@link VlieCapture}'s diagnostic handler for javac up to 25, where a
 * handler overrides {@code report} and receives a diagnostic after javac
 * has applied the lint configuration to it.
 */
final class VlieCaptureHandler extends Log.DiagnosticHandler {
    static final boolean REPORT_READY = false;

    private final Consumer<JCDiagnostic> seen;

    VlieCaptureHandler(Log log, Consumer<JCDiagnostic> seen, boolean popped) {
        log.super();
        this.seen = seen;
    }

    @Override
    public void report(JCDiagnostic d) {
        seen.accept(d);
        prev.report(d);
    }
}
