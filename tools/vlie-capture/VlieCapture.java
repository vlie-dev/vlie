// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.File;
import java.io.IOException;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;

import javax.tools.JavaFileObject;

import com.sun.source.util.JavacTask;
import com.sun.source.util.Plugin;
import com.sun.source.util.TaskEvent;
import com.sun.source.util.TaskListener;
import com.sun.tools.javac.api.BasicJavacTask;
import com.sun.tools.javac.processing.JavacFiler;
import com.sun.tools.javac.processing.JavacProcessingEnvironment;
import com.sun.tools.javac.util.Context;
import com.sun.tools.javac.util.JCDiagnostic;
import com.sun.tools.javac.util.Log;
import com.sun.tools.javac.util.Options;

/**
 * Records every diagnostic javac reports in one compilation of a build that
 * {@code vlie sync} runs, as lines of JSON in the directory the
 * {@code VLIE_CAPTURE_DIR} environment variable names (ADR-0592).
 *
 * <p>As a javac {@link Plugin} whose {@link #autoStart} is true, javac's
 * service loader starts it with no {@code -Xplugin}. It installs a
 * diagnostic handler of javac's {@link Log} that writes each diagnostic and
 * hands it on unchanged, so the build sees what it always sees. A diagnostic
 * a processor causes names the processor: the class whose method sits on
 * the stack just above {@code JavacProcessingEnvironment.callProcessor}.
 *
 * <p>As a program, {@link #main} is the javac a build runs forked: it puts
 * this class's directory on the processor path, or on the class path when no
 * processor path is given, and runs javac's command line in this JVM, which
 * the sync starts with the {@code --add-exports} the handler needs.
 *
 * <p>Built with the build's JDK against javac's internal API, with the
 * {@code VlieCaptureHandler} source of that javac's handler API. Another
 * javac may fail to load it, and then the compilation runs uncaptured.
 */
public final class VlieCapture implements Plugin {
    @Override
    public String getName() {
        return "VlieCapture";
    }

    @Override
    public boolean autoStart() {
        return true;
    }

    @Override
    public void init(JavacTask task, String... args) {
        String dir = System.getProperty("vlie.capture.dir");
        if (dir == null || dir.isEmpty()) {
            dir = System.getenv("VLIE_CAPTURE_DIR");
        }
        if (dir == null || dir.isEmpty()) {
            return;
        }
        try {
            if (!(task instanceof BasicJavacTask basic)) {
                throw new UnsupportedOperationException("the task is a " + task.getClass().getName());
            }
            install(basic, task, dir);
        } catch (Throwable unsupported) {
            // Another javac's internals: the compilation runs uncaptured,
            // and the sync reports that it did.
            String reason = unsupported.getClass().getName() + ": " + unsupported.getMessage();
            append(Path.of(dir, UUID.randomUUID() + ".jsonl"),
                    "{\"disabled\":" + quote(reason) + "}\n");
        }
    }

    private void install(BasicJavacTask basic, JavacTask task, String dir) {
        Context context = basic.getContext();
        Log log = Log.instance(context);
        Options options = Options.instance(context);
        Path out = Path.of(dir, UUID.randomUUID() + ".jsonl");
        StringBuilder header = new StringBuilder("{\"compilation\":true");
        field(header, "output", options.get("-d"));
        field(header, "proc", options.get("-proc:"));
        field(header, "processor", options.get("-processor"));
        header.append("}\n");
        append(out, header.toString());
        requireMatchingHandler();
        new VlieCaptureHandler(log, d -> append(out, line(d, owners.get(d))), false);
        // A round defers its diagnostics and reports them after its
        // processors return, so the processor is read while the round runs,
        // by a handler above the round's own, taken off before javac pops
        // the round's.
        // The class files a round's processors generated: javac's next
        // `Round` enters them as its roots, so each round's are written when
        // it ends, but the last round's, which javac's `Filer` warns about
        // with `proc.file.create.last.round` and no round reads (ADR-0605).
        // The processing environment exists once a round runs.
        task.addTaskListener(new TaskListener() {
            private Log.DiagnosticHandler attributing;
            private boolean lastRound;

            @Override
            public void started(TaskEvent e) {
                if (e.getKind() == TaskEvent.Kind.ANNOTATION_PROCESSING_ROUND) {
                    lastRound = false;
                    attributing = new VlieCaptureHandler(log, d -> {
                        String processor = processor();
                        if (processor != null) {
                            owners.put(d, processor);
                        }
                        if ("compiler.warn.proc.file.create.last.round".equals(d.getCode())) {
                            lastRound = true;
                        }
                    }, true);
                }
            }

            @Override
            public void finished(TaskEvent e) {
                if (e.getKind() != TaskEvent.Kind.ANNOTATION_PROCESSING_ROUND) {
                    return;
                }
                if (attributing != null) {
                    log.popDiagnosticHandler(attributing);
                    attributing = null;
                }
                if (lastRound) {
                    return;
                }
                JavacFiler filer = (JavacFiler) JavacProcessingEnvironment.instance(context).getFiler();
                for (Map<String, JavaFileObject> classes : filer.getGeneratedClasses().values()) {
                    for (Map.Entry<String, JavaFileObject> entry : classes.entrySet()) {
                        StringBuilder text = new StringBuilder("{");
                        text.append("\"generated\":").append(quote(entry.getKey()));
                        field(text, "file", new File(entry.getValue().toUri()).getAbsolutePath());
                        append(out, text.append("}\n").toString());
                    }
                }
            }
        });
    }

    /**
     * Fails unless {@link VlieCaptureHandler} was built for this javac's
     * handler API: a build's compile may run on another JDK than the one the
     * plugin was built with, and a handler of the other API fails only once
     * a diagnostic reaches it.
     */
    private static void requireMatchingHandler() {
        boolean reportReady = false;
        for (java.lang.reflect.Method method : Log.DiagnosticHandler.class.getDeclaredMethods()) {
            reportReady |= method.getName().equals("reportReady");
        }
        if (reportReady != VlieCaptureHandler.REPORT_READY) {
            throw new UnsupportedOperationException(
                    "the plugin was built for another javac's diagnostic handler");
        }
    }

    /** The processor each diagnostic a round reported came from. */
    private final Map<JCDiagnostic, String> owners = new IdentityHashMap<>();

    private static String line(JCDiagnostic d, String owner) {
        StringBuilder text = new StringBuilder("{");
        text.append("\"key\":").append(quote(d.getCode()));
        field(text, "kind", d.getKind().name());
        JavaFileObject source = d.getSource();
        if (source != null) {
            field(text, "file", new File(source.toUri()).getAbsolutePath());
            text.append(",\"line\":").append(d.getLineNumber());
            text.append(",\"column\":").append(d.getColumnNumber());
            // javac's position, as an index into the file's characters,
            // which a tab doesn't widen as it does the column.
            text.append(",\"offset\":").append(d.getPosition());
        }
        field(text, "message", d.getMessage(Locale.ROOT));
        String processor = owner != null ? owner : processor();
        field(text, "processor", processor != null ? processor : namedProcessor(d));
        return text.append("}\n").toString();
    }

    /**
     * The processor a key of {@code ProcessorState}'s checks names among its
     * arguments: javac reports them from its own code, with no processor on
     * the stack.
     */
    private static String namedProcessor(JCDiagnostic d) {
        int index = switch (d.getCode()) {
            case "compiler.warn.proc.redundant.types.with.wildcard" -> 0;
            case "compiler.warn.proc.processor.incompatible.source.version",
                 "compiler.warn.proc.malformed.supported.string",
                 "compiler.warn.proc.duplicate.supported.annotation",
                 "compiler.warn.proc.duplicate.option.name" -> 1;
            default -> -1;
        };
        Object[] args = d.getArgs();
        return index >= 0 && index < args.length ? String.valueOf(args[index]) : null;
    }

    /** The processor whose call reported the diagnostic, or null. */
    private static String processor() {
        StackTraceElement[] stack = Thread.currentThread().getStackTrace();
        for (int i = 1; i < stack.length; i++) {
            String owner = stack[i].getClassName();
            String method = stack[i].getMethodName();
            boolean call = owner.equals("com.sun.tools.javac.processing.JavacProcessingEnvironment")
                && method.equals("callProcessor");
            boolean init = owner.equals("com.sun.tools.javac.processing.JavacProcessingEnvironment$ProcessorState")
                && method.equals("<init>");
            if (call || init) {
                // A build tool may wrap each processor, as Gradle's
                // `TimeTrackingProcessor` does; the processor is the
                // outermost frame above javac's call that isn't the build
                // tool's or the platform's.
                for (int j = i - 1; j > 0; j--) {
                    String frame = stack[j].getClassName();
                    if (!frame.startsWith("org.gradle.") && !frame.startsWith("org.apache.maven.")
                            && !frame.startsWith("org.codehaus.plexus.") && !frame.startsWith("java.")
                            && !frame.startsWith("jdk.") && !frame.startsWith("com.sun.")
                            && !frame.startsWith("javax.") && !frame.startsWith("VlieCapture")) {
                        return frame;
                    }
                }
                return null;
            }
        }
        return null;
    }

    private static void field(StringBuilder text, String name, String value) {
        if (value != null) {
            text.append(",\"").append(name).append("\":").append(quote(value));
        }
    }

    private static String quote(String value) {
        StringBuilder text = new StringBuilder("\"");
        for (char c : value.toCharArray()) {
            switch (c) {
                case '"' -> text.append("\\\"");
                case '\\' -> text.append("\\\\");
                case '\n' -> text.append("\\n");
                case '\r' -> text.append("\\r");
                case '\t' -> text.append("\\t");
                default -> {
                    if (c < 0x20) {
                        text.append(String.format("\\u%04x", (int) c));
                    } else {
                        text.append(c);
                    }
                }
            }
        }
        return text.append('"').toString();
    }

    private static synchronized void append(Path out, String text) {
        try (Writer writer = Files.newBufferedWriter(out, StandardCharsets.UTF_8,
                StandardOpenOption.CREATE, StandardOpenOption.APPEND)) {
            writer.write(text);
        } catch (IOException e) {
            // A capture that can't be written leaves the compilation as it
            // was; the sync reads what it finds.
        }
    }

    /**
     * Runs javac's command line over {@code args} with this plugin found.
     *
     * <p>Started with {@code vlie.capture.relaunch} set, as the Windows
     * wrapper starts it because {@code cmd.exe} can't split its arguments as
     * javac does, it first starts one more JVM with this JVM's options and
     * each {@code -J} option of {@code args}, running this {@code main} over
     * the rest, and exits as that one does.
     */
    public static void main(String[] args) throws IOException, InterruptedException {
        String self = Path.of(System.getProperty("vlie.capture.home", ".")).toString();
        if (Boolean.getBoolean("vlie.capture.relaunch")) {
            List<String> jvm = new ArrayList<>();
            List<String> rest = new ArrayList<>();
            for (String arg : args) {
                if (arg.startsWith("-J")) {
                    jvm.add(arg.substring(2));
                } else {
                    rest.add(arg);
                }
            }
            if (!jvm.isEmpty()) {
                List<String> command = new ArrayList<>();
                command.add(Path.of(System.getProperty("java.home"), "bin", "java").toString());
                for (String option : java.lang.management.ManagementFactory.getRuntimeMXBean()
                        .getInputArguments()) {
                    if (!option.startsWith("-Dvlie.capture.relaunch")) {
                        command.add(option);
                    }
                }
                command.addAll(jvm);
                command.add("-cp");
                command.add(self);
                command.add(VlieCapture.class.getName());
                command.addAll(rest);
                System.exit(new ProcessBuilder(command).inheritIO().start().waitFor());
            }
        }
        List<String> words = new ArrayList<>();
        for (String arg : args) {
            if (arg.startsWith("@")) {
                words.addAll(argFile(Path.of(arg.substring(1))));
            } else if (!arg.startsWith("-J")) {
                words.add(arg);
            }
        }
        boolean placed = false;
        for (int i = 0; i + 1 < words.size(); i++) {
            String word = words.get(i);
            if (word.equals("-processorpath") || word.equals("--processor-path")) {
                words.set(i + 1, words.get(i + 1) + File.pathSeparator + self);
                placed = true;
            } else if (word.equals("--processor-module-path")) {
                placed = true;
            }
        }
        for (int i = 0; !placed && i + 1 < words.size(); i++) {
            String word = words.get(i);
            if (word.equals("-classpath") || word.equals("-cp") || word.equals("--class-path")) {
                words.set(i + 1, words.get(i + 1) + File.pathSeparator + self);
                placed = true;
            }
        }
        if (!placed) {
            String inherited = System.getenv("CLASSPATH");
            words.add(0, (inherited == null ? "." : inherited) + File.pathSeparator + self);
            words.add(0, "-classpath");
        }
        System.exit(com.sun.tools.javac.Main.compile(words.toArray(new String[0])));
    }

    /** The words of a javac argument file: whitespace-separated, with quotes. */
    private static List<String> argFile(Path file) throws IOException {
        List<String> words = new ArrayList<>();
        String text = Files.readString(file);
        StringBuilder word = new StringBuilder();
        boolean inWord = false;
        char quote = 0;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (quote != 0) {
                if (c == quote) {
                    quote = 0;
                } else if (c == '\\' && i + 1 < text.length()) {
                    word.append(text.charAt(++i));
                } else {
                    word.append(c);
                }
            } else if (c == '"' || c == '\'') {
                quote = c;
                inWord = true;
            } else if (Character.isWhitespace(c)) {
                if (inWord) {
                    words.add(word.toString());
                    word.setLength(0);
                    inWord = false;
                }
            } else {
                word.append(c);
                inWord = true;
            }
        }
        if (inWord) {
            words.add(word.toString());
        }
        return words;
    }
}
