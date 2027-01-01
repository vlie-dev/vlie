// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Runs javac with its own command-line arguments and prints each diagnostic
// as `-XDrawDiagnostics` prints it, with the file's full path in place of its
// base name, so a diagnostic names the one file it belongs to (ADR-0576).

import java.io.PrintWriter;
import java.util.Locale;

import javax.tools.Diagnostic;
import javax.tools.DiagnosticListener;
import javax.tools.JavaFileObject;

import com.sun.tools.javac.file.JavacFileManager;
import com.sun.tools.javac.main.Main;
import com.sun.tools.javac.util.Context;
import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;

public class FullPathJavac {
    public static void main(String[] args) {
        PrintWriter out = new PrintWriter(System.out, true);
        PrintWriter err = new PrintWriter(System.err, true);
        Context context = new Context();
        DiagnosticListener<JavaFileObject> listener = new DiagnosticListener<>() {
            @Override
            public void report(Diagnostic<? extends JavaFileObject> d) {
                JCDiagnostic diagnostic = (JCDiagnostic) d;
                var formatter = Log.instance(context).getDiagnosticFormatter();
                String line = formatter.format(diagnostic, Locale.getDefault());
                JavaFileObject source = diagnostic.getSource();
                if (line == null || line.equals("null")) {
                    // The raw formatter returns null when formatting an
                    // argument throws, which reaches here as null or as the
                    // text "null", and javac itself prints "null": the
                    // diagnostic's own position and key still say what it is.
                    // The same position forms the raw formatter writes.
                    String where;
                    if (diagnostic.getPosition() != Diagnostic.NOPOS && source != null) {
                        where = source.getName() + ":" + diagnostic.getLineNumber() + ":"
                                + diagnostic.getColumnNumber() + ":";
                    } else if (source != null && source.getKind() == JavaFileObject.Kind.CLASS) {
                        where = formatter.formatSource(diagnostic, false, null) + ":-:-:";
                    } else {
                        where = "-";
                    }
                    line = where + " " + diagnostic.getCode();
                } else if (source != null && source.getKind() == JavaFileObject.Kind.SOURCE) {
                    String shortName = formatter.formatSource(diagnostic, false, null);
                    if (line.startsWith(shortName + ":")) {
                        line = source.getName() + line.substring(shortName.length());
                    }
                }
                err.println(line);
            }
        };
        context.put(DiagnosticListener.class, listener);
        JavacFileManager.preRegister(context);
        Main.Result result = new Main("javac", out, err).compile(args, context);
        out.flush();
        err.flush();
        System.exit(result.exitCode);
    }
}
