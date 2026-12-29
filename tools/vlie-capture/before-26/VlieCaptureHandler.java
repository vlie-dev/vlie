// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;

/**
 * A diagnostic handler of javac's {@link Log} that shows each diagnostic to
 * {@link #seen} and hands it on unchanged, for a javac before JDK 26, which
 * gives a handler only the diagnostics its lint options let through.
 */
abstract class VlieCaptureHandler extends Log.DiagnosticHandler {
    /**
     * Puts this handler above {@code log}'s current one.
     *
     * @param passing whether javac takes the handler off again before the
     *     compilation ends, which this javac's handlers needn't know
     */
    VlieCaptureHandler(Log log, boolean passing) {
        log.super();
    }

    /** Sees {@code d} before the handler below does. */
    abstract void seen(JCDiagnostic d);

    @Override
    public void report(JCDiagnostic d) {
        seen(d);
        prev.report(d);
    }
}
