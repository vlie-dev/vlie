// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.File;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.PrintWriter;
import java.io.PrintStream;
import java.io.StringWriter;
import java.nio.charset.StandardCharsets;
import java.text.MessageFormat;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.ListResourceBundle;
import java.util.Locale;
import java.util.regex.Pattern;

import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.ToolProvider;

import com.sun.source.util.JavacTask;
import com.sun.tools.javac.api.ClientCodeWrapper;
import com.sun.tools.javac.code.Kinds.KindName;
import com.sun.tools.javac.util.JCDiagnostic;

/**
 * Compiles the given source files with the running JDK's javac and prints one
 * tab-separated line per diagnostic: the source's absolute path, the line, the
 * column, the kind, the key, the first fragment key among the arguments and
 * the symbol kind of the first argument, each "-" when absent.
 *
 * <p>The verdict command and the oracle run this instead of reading javac's
 * printed output, because that output names a file without its directory, and
 * a fixture's two {@code module-info.java} files would be indistinguishable.
 *
 * <p>javac reports each documentation comment problem {@code -Xdoclint} finds
 * as {@code proc.messager} with the problem's message; this helper prints the
 * doclint key whose message it is instead, such as {@code dc.bad.entity}, at
 * the diagnostic's level, so each problem pairs by its own key.
 *
 * <p>javac runs with {@code --should-stop=ifError=FLOW} unless the caller
 * passes a stop policy of its own. By default javac stops attributing and
 * flow-checking once it has reported an error, which hides errors that are
 * real whatever comes first; with this policy it reports every error each
 * stage up to flow analysis finds, which is what Vlie is compared with.
 *
 * <p>Usage: {@code java --add-exports jdk.compiler/com.sun.tools.javac.util=ALL-UNNAMED
 * --add-exports jdk.compiler/com.sun.tools.javac.code=ALL-UNNAMED
 * --add-exports jdk.compiler/com.sun.tools.javac.api=ALL-UNNAMED
 * --add-exports jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED
 * --add-exports jdk.javadoc/jdk.javadoc.internal.doclint.resources=ALL-UNNAMED
 * JavacVerdict.java [javac options...] -- file...}
 *
 * <p>With {@code --vlie-types-only} immediately after the source launcher
 * file, emit attributed type records from a separate analysis run, without
 * class generation. A final marker distinguishes successful extraction (even
 * for a rejected input) from incomplete helper output. This run disables
 * javac's parser-only string-literal folding so written concatenation
 * operands remain available to attribution and source-range comparison.
 */
public final class JavacVerdict {
    public static void main(String[] args) throws Exception {
        if (args.length == 1 && args[0].equals("--vlie-worker")) {
            worker();
            return;
        }
        compile(args, false);
    }

    /** Independent compiler tasks, with length-framed UTF-8 argument and result streams. */
    private static void worker() throws Exception {
        DataInputStream input = new DataInputStream(System.in);
        DataOutputStream output = new DataOutputStream(System.out);
        PrintStream originalOut = System.out;
        PrintStream originalErr = System.err;
        while (true) {
            int count;
            try {
                count = input.readInt();
            } catch (EOFException done) {
                return;
            }
            String[] args = new String[count];
            for (int i = 0; i < count; i++) {
                int size = input.readInt();
                byte[] bytes = input.readNBytes(size);
                if (bytes.length != size) throw new EOFException("incomplete compiler argument");
                args[i] = new String(bytes, StandardCharsets.UTF_8);
            }
            ByteArrayOutputStream stdout = new ByteArrayOutputStream();
            ByteArrayOutputStream stderr = new ByteArrayOutputStream();
            boolean succeeded = true;
            try (PrintStream capturedOut = new PrintStream(stdout, true, StandardCharsets.UTF_8);
                 PrintStream capturedErr = new PrintStream(stderr, true, StandardCharsets.UTF_8)) {
                System.setOut(capturedOut);
                System.setErr(capturedErr);
                try {
                    // The worker is reserved for invocations whose path options
                    // are absolute and refer to existing, tool-created paths.
                    compile(args, true);
                } catch (Exception | AssertionError failure) {
                    succeeded = false;
                    failure.printStackTrace(capturedErr);
                } finally {
                    System.setOut(originalOut);
                    System.setErr(originalErr);
                }
            }
            output.writeBoolean(succeeded);
            output.writeInt(stdout.size());
            stdout.writeTo(output);
            output.writeInt(stderr.size());
            stderr.writeTo(output);
            output.flush();
        }
    }

    private static void compile(String[] args, boolean worker) throws Exception {
        List<String> options = new ArrayList<>();
        List<File> files = new ArrayList<>();
        boolean typesOnly = args.length > 0 && args[0].equals("--vlie-types-only");
        boolean inFiles = false;
        for (int index = typesOnly ? 1 : 0; index < args.length; index++) {
            String arg = args[index];
            if (!inFiles && arg.equals("--")) {
                inFiles = true;
            } else if (inFiles) {
                files.add(new File(arg));
            } else {
                options.add(arg);
            }
        }
        if (options.stream().noneMatch(o -> o.startsWith("--should-stop") || o.startsWith("-XDshould-stop"))) {
            options.add(0, "--should-stop=ifError=FLOW");
        }
        if (typesOnly) options.add("-XDallowStringFolding=false");
        JavaCompiler javac = ToolProvider.getSystemJavaCompiler();
        DiagnosticCollector<JavaFileObject> collector = new DiagnosticCollector<>();
        boolean succeeded;
        try (StandardJavaFileManager manager = javac.getStandardFileManager(collector, Locale.ROOT, null)) {
            // A word that is no option and no option's value is a class name
            // javac's command line takes as an operand, which the compiler
            // interface takes apart from the options. The compiler and its
            // file manager each know their own options' arities.
            List<String> classes = new ArrayList<>();
            List<String> flags = new ArrayList<>();
            for (int i = 0; i < options.size(); i++) {
                String word = options.get(i);
                if (!word.startsWith("-")) {
                    classes.add(word);
                    continue;
                }
                flags.add(word);
                // `-proc:only`, `-Akey=value` and `--opt=value` carry their
                // value in their own word, though the checkers count one.
                int values = word.contains(":") || word.contains("=") || word.startsWith("-A")
                    ? 0
                    : Math.max(javac.isSupportedOption(word), manager.isSupportedOption(word));
                for (int v = 0; v < values && i + 1 < options.size(); v++) {
                    flags.add(options.get(++i));
                }
            }
            Iterable<? extends JavaFileObject> units = manager.getJavaFileObjectsFromFiles(files);
            JavaCompiler.CompilationTask task;
            try {
                task = javac.getTask(null, manager, collector, flags, classes.isEmpty() ? null : classes, units);
            } catch (IllegalArgumentException rejected) {
                if (typesOnly) {
                    // Invalid compiler arguments leave no attributed source.
                    System.out.println("VLIE_TYPES_COMPLETE");
                    return;
                }
                // The compiler interface throws for an option value the file
                // manager rejects, where javac's command line reports it as a
                // diagnostic and compiles nothing; run that instead.
                System.out.print(commandLine(options, files));
                System.out.println(PARSED + "0\t-");
                return;
            }
            if (typesOnly) {
                try {
                    JavacTypes.extract((JavacTask) task, annotationProcessing(options));
                } catch (IllegalStateException rejected) {
                    // Invalid option combinations prevent any attribution.
                    // Other failures must not become an apparently empty type record.
                    boolean invalidOptions = collector.getDiagnostics().stream().anyMatch(d -> d.getSource() == null
                        && d.getKind() == Diagnostic.Kind.ERROR);
                    // Some source/target conflicts are thrown by Arguments.validate
                    // before the task has installed its diagnostic listener.
                    for (StackTraceElement frame : rejected.getStackTrace()) {
                        if (frame.getClassName().equals("com.sun.tools.javac.main.Arguments")
                            && frame.getMethodName().equals("validate")) invalidOptions = true;
                    }
                    if (!invalidOptions) throw rejected;
                    String message = String.valueOf(rejected.getMessage()).replace('\n', ' ').replace('\r', ' ').replace('\t', ' ');
                    System.out.println("VLIE_TYPES_PARTIAL\tjavac argument validation: " + message);
                }
                System.out.println("VLIE_TYPES_COMPLETE");
                return;
            }
            // No task listener: one makes javac build analyze events, which
            // fail on some trees its own command line compiles.
            try {
                succeeded = task.call();
            } catch (IllegalStateException rejected) {
                // `Arguments.validate` throws for an option conflict, such as
                // `source.target.conflict`, through the compiler interface,
                // where javac's command line reports it as a diagnostic and
                // compiles nothing; run that instead.
                System.out.print(commandLine(options, files));
                System.out.println(PARSED + "0\t-");
                return;
            }
        }
        // A run that failed with no diagnostic naming a file stopped at its
        // options and judged no file; any other judged its files.
        boolean judged = succeeded
            || collector.getDiagnostics().stream().anyMatch(d -> d.getSource() != null);
        List<String[]> doclint = options.stream().anyMatch(o -> o.startsWith("-Xdoclint"))
            ? doclintMessages()
            : Collections.emptyList();
        StringBuilder out = new StringBuilder();
        for (Diagnostic<? extends JavaFileObject> d : collector.getDiagnostics()) {
            String source = d.getSource() == null ? "-" : new File(d.getSource().toUri()).getAbsolutePath();
            String fragment = "-";
            String kind = "-";
            JCDiagnostic jc = unwrap(d);
            if (jc != null) {
                Object[] arguments = jc.getArgs();
                if (arguments.length > 0 && arguments[0] instanceof KindName name) {
                    kind = name.toString();
                }
                for (Object argument : arguments) {
                    if (argument instanceof JCDiagnostic nested) {
                        fragment = nested.getCode();
                        break;
                    }
                }
            }
            String code = d.getCode();
            if (code != null && code.endsWith(".proc.messager")) {
                String key = doclintKey(doclint, d.getMessage(Locale.ROOT));
                if (key != null) {
                    code = code.substring(0, code.length() - "proc.messager".length()) + key;
                }
            }
            out.append(source).append('\t')
                .append(d.getLineNumber()).append('\t')
                .append(d.getColumnNumber()).append('\t')
                .append(d.getKind()).append('\t')
                .append(code).append('\t')
                .append(fragment).append('\t')
                .append(kind).append('\n');
        }
        // The compiler interface's file manager reads the path options
        // without javac's lint settings, so it never reports a missing path
        // element; javac's command line, run over the same options, does.
        if (!worker && options.stream().anyMatch(PATH_OPTIONS::contains)) {
            for (String line : commandLine(options, files).split("\n")) {
                if (line.contains("\tcompiler.warn.path.element.not.found\t")) {
                    out.append(line).append('\n');
                }
            }
        }
        out.append(PARSED).append(judged ? 1 : 0).append("\t-\n");
        System.out.print(out);
    }

    /** The options whose values javac's file manager reads as paths. */
    private static final List<String> PATH_OPTIONS = List.of(
        "-classpath", "-cp", "--class-path", "-sourcepath", "--source-path",
        "-processorpath", "--processor-path", "--module-path", "-p",
        "--upgrade-module-path", "--patch-module", "-bootclasspath", "--boot-class-path");

    /** Whether the compiler can run processors that insert their own AST nodes. */
    private static boolean annotationProcessing(List<String> options) {
        String mode = "";
        for (String option : options) {
            if (option.startsWith("-proc:")) mode = option;
        }
        if (mode.equals("-proc:none")) return false;
        if (!mode.isEmpty()) return true;
        return options.stream().anyMatch(option -> option.equals("-processor")
            || option.equals("-processorpath") || option.startsWith("--processor-path")
            || option.startsWith("--processor-module-path"));
    }

    /**
     * The line that closes the output with whether javac judged the files, 1
     * or 0, as a note's key and fragment: a run that failed with no
     * diagnostic naming a file stopped before them, at its options, so it
     * gives no verdict on any file.
     */
    private static final String PARSED = "-\t0\t0\tNOTE\tvlie.verdict.parsed\t";

    /**
     * javac's command line run over {@code options} and {@code files} with
     * {@code -XDrawDiagnostics}, each diagnostic it prints with no file as
     * a line of this helper's output. The command line stops before reading
     * a file when an option is rejected, so no diagnostic names one.
     */
    private static String commandLine(List<String> options, List<File> files) {
        List<String> args = new ArrayList<>(options);
        args.add(0, "-XDrawDiagnostics");
        for (File file : files) {
            args.add(file.getPath());
        }
        StringWriter text = new StringWriter();
        com.sun.tools.javac.Main.compile(args.toArray(new String[0]), new PrintWriter(text));
        StringBuilder out = new StringBuilder();
        for (String line : text.toString().split("\n")) {
            if (!line.startsWith("- compiler.")) {
                continue;
            }
            String key = line.substring(2).split("[: ]", 2)[0];
            String kind = key.startsWith("compiler.err.") ? "ERROR" : "WARNING";
            out.append("-\t0\t0\t").append(kind).append('\t').append(key).append("\t-\t-\n");
        }
        return out.toString();
    }

    /**
     * Each doclint message key with the pattern its message matches, the
     * longest template first so a specific message wins over a general one.
     */
    private static List<String[]> doclintMessages() throws Exception {
        List<String[]> table = new ArrayList<>();
        // doclint's own checks.
        ListResourceBundle doclint = bundle("jdk.javadoc.internal.doclint.resources.doclint");
        for (String key : Collections.list(doclint.getKeys())) {
            table.add(new String[] {key, doclint.getString(key)});
        }
        // The comment parser's errors, which doclint passes on, are javac's
        // own `compiler.err.dc.*` messages.
        ListResourceBundle javac = bundle("com.sun.tools.javac.resources.compiler");
        for (String key : Collections.list(javac.getKeys())) {
            for (String prefix : new String[] {"compiler.err.", "compiler.warn."}) {
                if (key.startsWith(prefix + "dc.")) {
                    table.add(new String[] {key.substring(prefix.length()), javac.getString(key)});
                }
            }
        }
        table.sort((a, b) -> b[1].length() - a[1].length());
        return table;
    }

    private static ListResourceBundle bundle(String name) throws Exception {
        return (ListResourceBundle) Class.forName(name).getDeclaredConstructor().newInstance();
    }

    /** The doclint key whose message template {@code message} fills, or null. */
    private static String doclintKey(List<String[]> table, String message) {
        if (message == null) {
            return null;
        }
        for (String[] entry : table) {
            if (pattern(entry[1]).matcher(message).matches()) {
                return entry[0];
            }
        }
        return null;
    }

    /** A pattern matching every message {@code template} formats to. */
    private static Pattern pattern(String template) {
        // MessageFormat's own quoting decides which text is literal.
        String literal = new MessageFormat(template.replaceAll("\\{\\d+[^}]*}", "\u0000"))
            .format(new Object[0]);
        StringBuilder regex = new StringBuilder();
        for (String part : literal.split("\u0000", -1)) {
            if (regex.length() > 0) {
                regex.append("(?s).*?");
            }
            regex.append(Pattern.quote(part));
        }
        return Pattern.compile(regex.toString(), Pattern.DOTALL);
    }

    /** The javac diagnostic behind the API's wrapper, or null. */
    private static JCDiagnostic unwrap(Diagnostic<?> d) {
        if (d instanceof JCDiagnostic jc) {
            return jc;
        }
        if (d instanceof ClientCodeWrapper.DiagnosticSourceUnwrapper wrapper) {
            return wrapper.d;
        }
        return null;
    }
}
