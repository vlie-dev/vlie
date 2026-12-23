// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import com.sun.source.util.JavacTask;
import java.io.IOException;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.SimpleJavaFileObject;
import javax.tools.ToolProvider;

/**
 * Parses Java files with the running JDK's javac, stopping after the parser,
 * and prints one tab-separated line per file javac rejects: the file's label,
 * the UTF-8 byte offset of its earliest syntax error, and that error's key,
 * each "-" when javac gives no position.
 *
 * <p>Standard input holds one {@code label<TAB>absolute path} line per file.
 * A file javac accepts prints nothing. Preview features are enabled, so a
 * preview construct is judged by its syntax and never by the release gate.
 *
 * <p>Usage: {@code java JavacParseManifest.java < files.tsv}
 */
public final class JavacParseManifest {
    private static final int BATCH = 200;

    private record Input(String label, String text) {}

    private static final class Source extends SimpleJavaFileObject {
        private final String text;

        Source(int index, String text) {
            super(URI.create("string:///f" + index + ".java"), Kind.SOURCE);
            this.text = text;
        }

        @Override
        public CharSequence getCharContent(boolean ignoreEncodingErrors) {
            return text;
        }
    }

    public static void main(String[] args) throws IOException {
        JavaCompiler compiler = ToolProvider.getSystemJavaCompiler();
        if (compiler == null) {
            System.err.println("no system Java compiler: run on a JDK, not a JRE");
            System.exit(2);
        }
        int release = Runtime.version().feature();
        List<Input> batch = new ArrayList<>();
        for (String line : new String(System.in.readAllBytes(), StandardCharsets.UTF_8).split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            int tab = line.indexOf('\t');
            String text = new String(Files.readAllBytes(Path.of(line.substring(tab + 1))), StandardCharsets.UTF_8);
            batch.add(new Input(line.substring(0, tab), text));
            if (batch.size() == BATCH) {
                parse(compiler, release, batch);
                batch.clear();
            }
        }
        parse(compiler, release, batch);
    }

    private static void parse(JavaCompiler compiler, int release, List<Input> inputs) throws IOException {
        if (inputs.isEmpty()) {
            return;
        }
        List<JavaFileObject> sources = new ArrayList<>();
        Map<String, Integer> byName = new HashMap<>();
        for (int i = 0; i < inputs.size(); i++) {
            Source source = new Source(i, inputs.get(i).text());
            sources.add(source);
            byName.put(source.toUri().toString(), i);
        }
        DiagnosticCollector<JavaFileObject> diagnostics = new DiagnosticCollector<>();
        JavacTask task = (JavacTask) compiler.getTask(
                null,
                null,
                diagnostics,
                List.of(
                        "--release", Integer.toString(release),
                        "--enable-preview",
                        "-proc:none",
                        "-Xlint:none",
                        // javac stops reporting at 100 errors by default, which would
                        // record every later broken file of a batch as accepted.
                        "-Xmaxerrs", Integer.toString(Integer.MAX_VALUE)),
                null,
                sources);
        task.parse();

        long[] first = new long[inputs.size()];
        String[] keys = new String[inputs.size()];
        boolean[] rejected = new boolean[inputs.size()];
        for (Diagnostic<? extends JavaFileObject> diagnostic : diagnostics.getDiagnostics()) {
            if (diagnostic.getKind() != Diagnostic.Kind.ERROR || diagnostic.getSource() == null) {
                continue;
            }
            int index = byName.get(diagnostic.getSource().toUri().toString());
            long position = diagnostic.getPosition();
            if (!rejected[index] || (position != Diagnostic.NOPOS && (first[index] == Diagnostic.NOPOS || position < first[index]))) {
                first[index] = position;
                keys[index] = diagnostic.getCode();
            }
            rejected[index] = true;
        }
        for (int i = 0; i < inputs.size(); i++) {
            if (!rejected[i]) {
                continue;
            }
            String text = inputs.get(i).text();
            String position = "-";
            if (first[i] != Diagnostic.NOPOS) {
                int end = (int) Math.min(first[i], text.length());
                position = Long.toString(text.substring(0, end).getBytes(StandardCharsets.UTF_8).length);
            }
            System.out.println(inputs.get(i).label() + "\t" + position + "\t" + (keys[i] == null ? "-" : keys[i]));
        }
    }
}
