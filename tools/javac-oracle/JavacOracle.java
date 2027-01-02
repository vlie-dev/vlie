// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.IOException;
import java.io.OutputStream;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.stream.Stream;

import javax.lang.model.element.AnnotationMirror;
import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.Modifier;
import javax.lang.model.element.ModuleElement;
import javax.lang.model.element.PackageElement;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.util.Elements;
import javax.lang.model.util.Types;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.StandardLocation;
import javax.tools.ToolProvider;

import com.sun.source.doctree.BlockTagTree;
import com.sun.source.doctree.DocCommentTree;
import com.sun.source.doctree.DocTree;
import com.sun.source.tree.AnnotationTree;
import com.sun.source.tree.BlockTree;
import com.sun.source.tree.BreakTree;
import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompilationUnitTree;
import com.sun.source.tree.ContinueTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.IfTree;
import com.sun.source.tree.ImportTree;
import com.sun.source.tree.LabeledStatementTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.LiteralTree;
import com.sun.source.tree.MemberReferenceTree;
import com.sun.source.tree.MemberSelectTree;
import com.sun.source.tree.MethodInvocationTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.NewClassTree;
import com.sun.source.tree.PackageTree;
import com.sun.source.tree.ParameterizedTypeTree;
import com.sun.source.tree.Scope;
import com.sun.source.tree.StatementTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TryTree;
import com.sun.source.tree.TypeParameterTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.DocSourcePositions;
import com.sun.source.util.DocTrees;
import com.sun.source.util.JavacTask;
import com.sun.source.util.SourcePositions;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import com.sun.tools.javac.tree.JCTree;

/**
 * Derives the facts a server comparison judges answers against (ADR-0487):
 * compiles a project with the running JDK's javac, reading its source roots and
 * classpath from the {@code .vlie/project.json} that {@code vlie sync} wrote, and
 * writes one JSON object per line.
 *
 * <p>Usage: {@code java --add-exports jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED
 * JavacOracle.java <project-dir> <out.jsonl> [--max-unresolved <n>]}
 *
 * <h2>The compile</h2>
 *
 * <p>Each module's compilations are compiled in turn, as one javac task each:
 * the compilations {@code project.json} names, or else {@code main} (the source
 * roots whose kind isn't {@code test}) and {@code test} (the test roots, against
 * every dependency scope and {@code main}), the derivation
 * {@code ModuleConfig::effective_compilations} makes. A relative root resolves
 * against the project directory, a file two roots reach is compiled once, by the
 * first, and
 * {@code module-info.java} is skipped, so every compile runs on the classpath.
 * Only Java roots are read: a root whose language is {@code java}, or one a named
 * compilation lists that no {@code source_roots} entry describes; a derived
 * compilation takes, as Vlie does, only the roots that state a language.
 * The classpath is the archives of the compilation's scopes and of every module
 * it depends on; the source roots of the compilations it depends on, in its own
 * module and in other modules, transitively, are its source path, so javac reads
 * them on demand and their facts come from their own compilation. The options
 * are {@code -proc:none -encoding UTF-8 -XDshould-stop.ifError=FLOW}, so an error
 * in one class never hides the attribution of the next, plus the {@code --release}
 * (or {@code --source}) and {@code --enable-preview} the model states; other
 * compiler arguments are ignored. Source-root excludes are ignored, as Vlie
 * ignores them.
 *
 * <h2>The output</h2>
 *
 * <p>Every line is an object whose {@code "k"} names its kind. A {@code file} is a
 * path relative to the project directory with {@code /} separators, or absolute
 * when the file is outside it. A position {@code [line, character]} is 0-based,
 * with the character counted in UTF-16 code units; a range
 * {@code [startLine, startCharacter, endLine, endCharacter]} is end-exclusive. A
 * {@code sym} identifies a symbol: a type's binary name ({@code a.B$C}), a
 * method's {@code Owner#name(erased,params)} with {@code <init>} for a
 * constructor, a field's {@code Owner#name}, a type parameter's
 * {@code Owner<T>}, and a local's or parameter's {@code local:<file>:<line>:<character>}
 * of its declared name. An {@code origin} is {@code source} (a project file),
 * {@code jdk} (a {@code java.*} or {@code jdk.*} module) or {@code classpath}.
 *
 * <ul>
 * <li>{@code file}: {@code file}, {@code module}, {@code compilation},
 * {@code lines}, {@code chars}. First in each file's section.
 * <li>{@code decl}: {@code file}, {@code kind} (class, interface, enum, record,
 * annotation, method, constructor, field, enum_constant, param, lambda_param,
 * local, type_param), {@code name}, {@code owner} (the package or type's
 * qualified name, or the enclosing method's sym for a local), {@code sym},
 * {@code name_range}, {@code range} (the whole declaration), {@code access}
 * (public, protected, package, private), {@code static}, {@code top} (a top-level
 * type), and {@code type} for a variable or a method's return type; a local
 * declared with {@code var} adds {@code var} (true), and its {@code type} is the
 * type javac inferred; a method or constructor with annotations adds
 * {@code annotations} (the binary names of their types, in source order); a
 * method that overrides, implements or hides a method of a supertype, as
 * javac's {@code Elements.overrides} and {@code Elements.hides} decide it,
 * adds {@code overrides} (true), and one that overrides or implements one adds
 * {@code overridden}: each such method of any supertype, as an object with its
 * {@code sym} and {@code origin}, in the order a walk of the supertypes finds
 * them.
 * <li>{@code block}: a pair of braces around a type's body, a method's body or
 * a block: {@code file}, {@code kind} (type, method, block), {@code range} (from
 * the {@code {} to just after the {@code }}) and {@code head} (where the
 * construct the braces belong to starts: the declaration with its modifiers,
 * the {@code new} of an anonymous class, the statement, the case, the lambda, or
 * the {@code {} itself for an else part, a finally block, a nested block and an
 * initializer). Only braces whose {@code }} is on a later line than their
 * {@code {} are facts.
 * <li>{@code comment}: a comment: {@code file}, {@code range}, {@code kind}
 * (line, block, javadoc; a {@code ///} comment is a line comment),
 * {@code urls} (each {@code http://} or {@code https://} URL in it, in order,
 * running to whitespace or one of {@code < > " ' `} and without trailing
 * {@code . , ; : ! ?} or an unbalanced closing {@code )} or {@code ]}) and
 * {@code inside} (the end of the comment's first word, a run of two or more
 * letters after a space, with no {@code @} or {@code #} before it on its line
 * and no unclosed {@code {} or {@code <} before it in the comment; absent when
 * no word qualifies).
 * <li>{@code ref}: an identifier naming a symbol: {@code file}, {@code range} (the
 * identifier), {@code name}, {@code sym}, {@code target_kind} (as decl's kind,
 * with local for every local-variable kind), {@code origin}, {@code target_file}
 * (when the origin is source), {@code class} (the binary name of the outermost
 * type declaring the target), {@code type} (a variable's type or a method's
 * return type), {@code type_sym} (the binary name of that type's erasure, when it
 * is a class type), {@code qualified} (true after a {@code .}) and {@code ctx}
 * (annotation, new or other). Identifiers inside import and package
 * declarations are not refs.
 * <li>{@code select}: a completion site after {@code expr.}, {@code Type.} or
 * {@code X::}: {@code file}, {@code pos} (just after the {@code .} or {@code ::}),
 * {@code kind} (member, static, method_ref), {@code receiver} (its type),
 * {@code receiver_kind} (local, param, lambda_param, field, type, call, new,
 * other), {@code name} (the identifier written there), {@code name_range} and
 * {@code members} (sorted names javac's {@code Elements.getAllMembers} gives
 * that {@code Trees.isAccessible} admits there: fields and methods, static ones
 * and member types only for a static select, methods only for a method
 * reference).
 * <li>{@code scope}: {@code file}, {@code pos} (the start of the last statement
 * of a method or constructor body, not the implicit {@code super()} call of an
 * empty one), {@code locals} (sorted names of the locals
 * and parameters {@code Trees.getScope} holds) and {@code fields} (sorted names
 * of the accessible fields of the enclosing classes).
 * <li>{@code super}: a named class or interface: {@code file}, {@code sym},
 * {@code name}, {@code kind}, {@code name_range}, {@code supers} (the binary
 * names of the erasures of its direct supertypes, without
 * {@code java.lang.Object} for an interface), {@code body_end} (just before its
 * closing brace) and {@code overridable} (sorted names of the inherited
 * methods it can override and doesn't).
 * <li>{@code call}: a method or constructor invocation: {@code file},
 * {@code range} (the method name, {@code this}, {@code super}, or the class name
 * after {@code new}), {@code caller} (the enclosing method's sym, or the
 * enclosing type's binary name outside a method), {@code callee},
 * {@code callee_kind} (method or constructor), {@code callee_file} (when in the
 * project), {@code name}, {@code ctx} (call or new), {@code paren} (just after
 * the {@code (}), {@code args} (each argument's start) and {@code overloads}
 * (the methods of that name the callee's type has).
 * <li>{@code import}: a single-type or static import: {@code file},
 * {@code name} (as written), {@code static}, {@code range} (its last
 * identifier), {@code sym} (the imported type's binary name, when it resolves)
 * and {@code types} (each identifier of the name that names a type, in source
 * order, as an object with the type's binary name {@code sym} and the
 * identifier's {@code range}; absent when none does).
 * <li>{@code lit}: a string literal or text block: {@code file}, {@code range}.
 * <li>{@code tag}: a block tag in a documentation comment: {@code file},
 * {@code at} (the position of its {@code @}), {@code name}.
 * <li>{@code label}: a statement label: {@code file}, {@code name},
 * {@code name_range} and {@code uses} (the range of the label in each
 * {@code break} and {@code continue} naming it, in source order).
 * <li>{@code diag}: an error or warning javac reports in the file:
 * {@code file}, {@code line}, {@code col} (0-based), {@code kind} (error,
 * warning), {@code key} (javac's diagnostic key).
 * <li>{@code summary}: last, once: {@code project}, {@code jdk}, {@code files},
 * {@code compilations}, a count per fact kind, {@code errors},
 * {@code unresolved} and {@code max_unresolved}, and {@code scan_failures}
 * when the scan of a file threw, which leaves that file's later facts out and
 * prints the file and the exception.
 * </ul>
 *
 * <p>Comments come from the oracle's own pass over the file's text, which skips
 * string and character literals and text blocks, rather than from javac's
 * tokenizer, which the {@code com.sun.source} API doesn't expose: javac keeps
 * only documentation comments, through {@code DocCommentTree}. The pass doesn't
 * translate Unicode escapes, so a quote or a slash written as one is read as
 * its six characters.
 *
 * <p>Files are in path order, each a {@code file} line, then its facts in source
 * order of their anchor (a range's or position's start, a decl's name, a
 * block's {@code {}), ties in tree-scan order. The output holds no time or machine state, so one revision
 * always gives the same bytes.
 *
 * <h2>The threshold</h2>
 *
 * <p>An unresolved symbol is a {@code compiler.err.cant.resolve*} or
 * {@code compiler.err.doesnt.exist} error. When the project has more of them
 * than {@code --max-unresolved} (default 0, since a synced project compiles),
 * the program writes no output, prints the first of them and the count, names
 * the project and exits with status 2, because facts derived from a broken
 * classpath would grade every server against the wrong answers.
 */
public final class JavacOracle {
    private JavacOracle() {}

    public static void main(String[] args) throws Exception {
        if (args.length < 2) {
            fail("usage: JavacOracle.java <project-dir> <out.jsonl> [--max-unresolved <n>]");
        }
        Path project = Path.of(args[0]).toAbsolutePath().normalize();
        Path out = Path.of(args[1]).toAbsolutePath();
        int maxUnresolved = 0;
        for (int i = 2; i < args.length; i++) {
            if (args[i].equals("--max-unresolved") && i + 1 < args.length) {
                maxUnresolved = Integer.parseInt(args[++i]);
            } else {
                fail("unknown argument " + args[i]);
            }
        }
        long started = System.nanoTime();
        Model model = Model.load(project);
        List<Unit> units = model.compilations();
        Map<String, Integer> counts = new TreeMap<>();
        int files = 0;
        int errors = 0;
        List<String> unresolved = new ArrayList<>();
        Path parts = Files.createTempDirectory("javac-oracle");
        try {
            for (Unit unit : units) {
                Result result = compile(project, unit, parts);
                files += unit.files.size();
                errors += result.errors;
                unresolved.addAll(result.unresolved);
                result.counts.forEach((k, v) -> counts.merge(k, v, Integer::sum));
            }
            String name = project.getFileName().toString();
            if (unresolved.size() > maxUnresolved) {
                for (String line : unresolved.subList(0, Math.min(20, unresolved.size()))) {
                    System.err.println(line);
                }
                System.err.println("javac-oracle: project " + name + ": " + unresolved.size()
                    + " unresolved-symbol errors exceed --max-unresolved " + maxUnresolved
                    + "; check that `vlie sync` saw every source root and dependency");
                System.exit(2);
            }
            Path partial = out.resolveSibling(out.getFileName() + "." + ProcessHandle.current().pid() + ".partial");
            try (OutputStream stream = Files.newOutputStream(partial)) {
                List<Path> sorted = new ArrayList<>();
                for (Unit unit : units) {
                    for (Source source : unit.files) {
                        sorted.add(parts.resolve(source.part));
                    }
                }
                sorted.sort(Comparator.comparing(p -> p.getFileName().toString()));
                for (Path part : sorted) {
                    Files.copy(part, stream);
                }
                Json summary = new Json("summary").str("project", name)
                    .str("jdk", System.getProperty("java.runtime.version"))
                    .num("files", files).num("compilations", units.size());
                for (Map.Entry<String, Integer> e : counts.entrySet()) {
                    summary.num(e.getKey(), e.getValue());
                }
                summary.num("errors", errors).num("unresolved", unresolved.size())
                    .num("max_unresolved", maxUnresolved);
                stream.write((summary.end() + "\n").getBytes(StandardCharsets.UTF_8));
            }
            // An atomic rename replaces an existing file in one step; a
            // plain replacing move deletes it first, and a concurrent reader
            // sees no file in between.
            Files.move(partial, out, StandardCopyOption.ATOMIC_MOVE);
            System.err.printf(Locale.ROOT, "javac-oracle: %s: %d files, %d errors, %d unresolved, %.1f s%n",
                name, files, errors, unresolved.size(), (System.nanoTime() - started) / 1e9);
        } finally {
            try (Stream<Path> walk = Files.walk(parts)) {
                walk.sorted(Comparator.reverseOrder()).forEach(p -> p.toFile().delete());
            }
        }
    }

    static void fail(String message) {
        System.err.println("javac-oracle: " + message);
        System.exit(1);
    }

    /** One source file of a compilation and the part file its facts go to. */
    record Source(Path path, String rel, String part) {}

    /** One javac task: a compilation's files, classpath and source path. */
    static final class Unit {
        final String module;
        final String compilation;
        final List<Source> files = new ArrayList<>();
        final List<Path> classpath;
        final List<Path> sourcepath;
        final List<String> options;

        Unit(String module, String compilation, List<Path> classpath, List<Path> sourcepath,
                List<String> options) {
            this.module = module;
            this.compilation = compilation;
            this.classpath = classpath;
            this.sourcepath = sourcepath;
            this.options = options;
        }
    }

    record Result(int errors, List<String> unresolved, Map<String, Integer> counts) {}

    static Result compile(Path project, Unit unit, Path parts) throws IOException {
        if (unit.files.isEmpty()) {
            return new Result(0, List.of(), Map.of());
        }
        JavaCompiler javac = ToolProvider.getSystemJavaCompiler();
        DiagnosticCollector<JavaFileObject> collector = new DiagnosticCollector<>();
        try (StandardJavaFileManager manager = javac.getStandardFileManager(collector, Locale.ROOT, StandardCharsets.UTF_8)) {
            manager.setLocationFromPaths(StandardLocation.CLASS_PATH, unit.classpath);
            manager.setLocationFromPaths(StandardLocation.SOURCE_PATH, unit.sourcepath);
            List<Path> paths = new ArrayList<>();
            for (Source s : unit.files) {
                paths.add(s.path);
            }
            Iterable<? extends JavaFileObject> objects = manager.getJavaFileObjectsFromPaths(paths);
            JavacTask task = (JavacTask) javac.getTask(null, manager, collector, unit.options, null, objects);
            List<CompilationUnitTree> trees = new ArrayList<>();
            task.parse().forEach(trees::add);
            task.analyze();
            Map<Path, Source> byPath = new HashMap<>();
            for (Source s : unit.files) {
                byPath.put(s.path.toAbsolutePath().normalize(), s);
            }
            Map<String, Integer> counts = new TreeMap<>();
            Map<Path, List<Diagnostic<? extends JavaFileObject>>> diags = new HashMap<>();
            int errors = 0;
            List<String> unresolved = new ArrayList<>();
            for (Diagnostic<? extends JavaFileObject> d : collector.getDiagnostics()) {
                if (d.getSource() == null || d.getKind() == Diagnostic.Kind.NOTE
                        || d.getKind() == Diagnostic.Kind.OTHER) {
                    continue;
                }
                Path path = Path.of(d.getSource().toUri()).toAbsolutePath().normalize();
                if (!byPath.containsKey(path)) {
                    continue;
                }
                diags.computeIfAbsent(path, p -> new ArrayList<>()).add(d);
                if (d.getKind() == Diagnostic.Kind.ERROR) {
                    errors++;
                    String code = d.getCode();
                    if (code.startsWith("compiler.err.cant.resolve") || code.equals("compiler.err.doesnt.exist")) {
                        unresolved.add(byPath.get(path).rel + ":" + d.getLineNumber() + ": "
                            + d.getMessage(Locale.ROOT).lines().findFirst().orElse(code));
                    }
                }
            }
            for (CompilationUnitTree cu : trees) {
                Path path = Path.of(cu.getSourceFile().toUri()).toAbsolutePath().normalize();
                Source source = byPath.get(path);
                if (source == null) {
                    continue;
                }
                Text text = new Text(cu.getSourceFile().getCharContent(true).toString());
                Scanner scanner = new Scanner(task, cu, text, source.rel, project);
                try (Writer w = Files.newBufferedWriter(parts.resolve(source.part), StandardCharsets.UTF_8)) {
                    scanner.emit(new Json("file").str("file", source.rel).str("module", unit.module)
                        .str("compilation", unit.compilation).num("lines", text.lineCount())
                        .num("chars", text.chars.length()), "file", -1);
                    try {
                        scanner.scan(new TreePath(cu), null);
                        scanner.comments();
                    } catch (RuntimeException ex) {
                        System.err.println("javac-oracle: " + source.rel + ": the scan stopped: " + ex);
                        counts.merge("scan_failures", 1, Integer::sum);
                    }
                    for (Diagnostic<? extends JavaFileObject> d : diags.getOrDefault(path, List.of())) {
                        int offset = d.getPosition() == Diagnostic.NOPOS
                            ? text.starts[Math.max(0, Math.min(text.starts.length - 1, (int) d.getLineNumber() - 1))]
                            : (int) d.getPosition();
                        int[] at = text.pos(offset);
                        scanner.emit(new Json("diag").str("file", source.rel).num("line", at[0]).num("col", at[1])
                            .str("kind", d.getKind() == Diagnostic.Kind.ERROR ? "error" : "warning")
                            .str("key", d.getCode()), "diag", offset);
                    }
                    for (String line : scanner.sortedLines()) {
                        w.write(line);
                        w.write('\n');
                    }
                }
                scanner.counts.forEach((k, v) -> counts.merge(k, v, Integer::sum));
            }
            return new Result(errors, unresolved, counts);
        }
    }

    /** A file's text and its line starts, for UTF-16 positions. */
    static final class Text {
        final String chars;
        final int[] starts;

        Text(String chars) {
            this.chars = chars;
            List<Integer> s = new ArrayList<>();
            s.add(0);
            for (int i = 0; i < chars.length(); i++) {
                char c = chars.charAt(i);
                if (c == '\n' || (c == '\r' && (i + 1 >= chars.length() || chars.charAt(i + 1) != '\n'))) {
                    s.add(i + 1);
                }
            }
            starts = s.stream().mapToInt(Integer::intValue).toArray();
        }

        int lineCount() {
            return starts.length;
        }

        int[] pos(int offset) {
            int lo = 0;
            int hi = starts.length - 1;
            while (lo < hi) {
                int mid = (lo + hi + 1) >>> 1;
                if (starts[mid] <= offset) {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            return new int[] {lo, offset - starts[lo]};
        }

        boolean identAt(int offset, String name) {
            return offset >= 0 && chars.startsWith(name, offset)
                && (offset + name.length() >= chars.length()
                    || !Character.isJavaIdentifierPart(chars.charAt(offset + name.length())))
                && (offset == 0 || !Character.isJavaIdentifierPart(chars.charAt(offset - 1)));
        }

        /** Skips whitespace and comments from offset. */
        int skipTrivia(int i, int end) {
            while (i < end) {
                char c = chars.charAt(i);
                if (Character.isWhitespace(c)) {
                    i++;
                } else if (chars.startsWith("//", i)) {
                    while (i < end && chars.charAt(i) != '\n' && chars.charAt(i) != '\r') {
                        i++;
                    }
                } else if (chars.startsWith("/*", i)) {
                    int close = chars.indexOf("*/", i + 2);
                    i = close < 0 ? end : close + 2;
                } else {
                    break;
                }
            }
            return i;
        }

        /** The offset of the first identifier token equal to name in [from, end), or -1. */
        int findIdent(int from, int end, String name) {
            int i = from;
            end = Math.min(end, chars.length());
            while (i < end) {
                i = skipTrivia(i, end);
                if (i >= end) {
                    break;
                }
                char c = chars.charAt(i);
                if (Character.isJavaIdentifierStart(c)) {
                    int j = i;
                    while (j < end && Character.isJavaIdentifierPart(chars.charAt(j))) {
                        j++;
                    }
                    if (j - i == name.length() && chars.startsWith(name, i)) {
                        return i;
                    }
                    i = j;
                } else if (c == '"' || c == '\'') {
                    i = skipLiteral(i, end);
                } else {
                    i++;
                }
            }
            return -1;
        }

        /** The offset just after the string, text block or character literal starting at i. */
        int skipLiteral(int i, int end) {
            char quote = chars.charAt(i);
            if (quote == '"' && chars.startsWith("\"\"\"", i)) {
                int close = chars.indexOf("\"\"\"", i + 3);
                return close < 0 ? end : close + 3;
            }
            i++;
            while (i < end && chars.charAt(i) != quote) {
                i += chars.charAt(i) == '\\' ? 2 : 1;
            }
            return i + 1;
        }

        /**
         * The offset of the first {@code {} in [from, end) outside comments,
         * literals and parentheses, or -1: a type body's opening brace after its
         * name, type parameters, record components and supertypes.
         */
        int findBrace(int from, int end) {
            int depth = 0;
            int i = from;
            end = Math.min(end, chars.length());
            while (i < end) {
                i = skipTrivia(i, end);
                if (i >= end) {
                    break;
                }
                char c = chars.charAt(i);
                if (c == '"' || c == '\'') {
                    i = skipLiteral(i, end);
                    continue;
                }
                if (c == '(') {
                    depth++;
                } else if (c == ')') {
                    depth--;
                } else if (c == '{' && depth == 0) {
                    return i;
                }
                i++;
            }
            return -1;
        }

        /** The offset just after the last `token` at or after floor and before offset, or -1. */
        int afterTokenBefore(int offset, String token, int floor) {
            int i = chars.lastIndexOf(token, offset - token.length());
            return i >= floor && i >= 0 ? i + token.length() : -1;
        }
    }

    /** Builds one JSON object line. */
    static final class Json {
        private final StringBuilder b = new StringBuilder();
        /** Whether no field is written yet, so the next needs no comma. */
        private boolean empty;

        Json(String kind) {
            b.append("{\"k\":\"").append(kind).append('"');
        }

        private Json() {
            b.append('{');
            empty = true;
        }

        /** An object nested in a fact, with no kind. */
        static Json object() {
            return new Json();
        }

        Json objects(String key, List<Json> values) {
            key(key);
            b.append('[');
            for (int i = 0; i < values.size(); i++) {
                if (i > 0) {
                    b.append(',');
                }
                b.append(values.get(i).end());
            }
            b.append(']');
            return this;
        }

        Json ranges(String key, List<int[]> values) {
            key(key);
            b.append('[');
            for (int i = 0; i < values.size(); i++) {
                if (i > 0) {
                    b.append(',');
                }
                int[] r = values.get(i);
                b.append('[').append(r[0]).append(',').append(r[1]).append(',').append(r[2]).append(',')
                    .append(r[3]).append(']');
            }
            b.append(']');
            return this;
        }

        Json str(String key, String value) {
            if (value != null) {
                key(key);
                quote(b, value);
            }
            return this;
        }

        Json num(String key, long value) {
            key(key);
            b.append(value);
            return this;
        }

        Json bool(String key, boolean value) {
            key(key);
            b.append(value);
            return this;
        }

        Json arr(String key, int[] values) {
            key(key);
            b.append('[');
            for (int i = 0; i < values.length; i++) {
                if (i > 0) {
                    b.append(',');
                }
                b.append(values[i]);
            }
            b.append(']');
            return this;
        }

        Json positions(String key, List<int[]> values) {
            key(key);
            b.append('[');
            for (int i = 0; i < values.size(); i++) {
                if (i > 0) {
                    b.append(',');
                }
                b.append('[').append(values.get(i)[0]).append(',').append(values.get(i)[1]).append(']');
            }
            b.append(']');
            return this;
        }

        Json strs(String key, Collection<String> values) {
            key(key);
            b.append('[');
            boolean first = true;
            for (String v : values) {
                if (!first) {
                    b.append(',');
                }
                first = false;
                quote(b, v);
            }
            b.append(']');
            return this;
        }

        String end() {
            return b.toString() + "}";
        }

        private void key(String key) {
            if (!empty) {
                b.append(',');
            }
            empty = false;
            b.append('"').append(key).append("\":");
        }

        static void quote(StringBuilder b, String s) {
            b.append('"');
            for (int i = 0; i < s.length(); i++) {
                char c = s.charAt(i);
                switch (c) {
                    case '"' -> b.append("\\\"");
                    case '\\' -> b.append("\\\\");
                    case '\n' -> b.append("\\n");
                    case '\r' -> b.append("\\r");
                    case '\t' -> b.append("\\t");
                    default -> {
                        if (c < 0x20) {
                            b.append(String.format(Locale.ROOT, "\\u%04x", (int) c));
                        } else {
                            b.append(c);
                        }
                    }
                }
            }
            b.append('"');
        }
    }

    /** Walks one compilation unit and collects its facts in source order. */
    record Line(int anchor, int seq, String text) {}

    static final class Scanner extends TreePathScanner<Void, Void> {
        private final List<Line> lines = new ArrayList<>();
        final Map<String, Integer> counts = new TreeMap<>();
        private final CompilationUnitTree cu;
        private final Text text;
        private final String rel;
        private final Path project;
        private final DocTrees trees;
        private final Elements elements;
        private final Types types;
        private final SourcePositions positions;
        private final Map<Element, String> localSyms = new IdentityHashMap<>();
        private final Map<Element, String> localKinds = new IdentityHashMap<>();
        private final Map<Tree, Scope> classScopes = new IdentityHashMap<>();
        private final Set<String> emittedDecls = new HashSet<>();
        /** The labels of the statements being scanned, innermost first. */
        private final ArrayDeque<LabelFact> labels = new ArrayDeque<>();
        private int importDepth;

        Scanner(JavacTask task, CompilationUnitTree cu, Text text, String rel, Path project) {
            this.cu = cu;
            this.text = text;
            this.rel = rel;
            this.project = project;
            this.trees = DocTrees.instance(task);
            this.elements = task.getElements();
            this.types = task.getTypes();
            this.positions = trees.getSourcePositions();
        }

        /** Records a fact anchored at a source offset; the file's facts are written in anchor order. */
        void emit(Json json, String kind, int anchor) {
            lines.add(new Line(anchor, lines.size(), json.end()));
            counts.merge(kind, 1, Integer::sum);
        }

        /** The facts by anchor, ties in the order they were found. */
        List<String> sortedLines() {
            List<Line> sorted = new ArrayList<>(lines);
            sorted.sort(Comparator.comparingInt(Line::anchor).thenComparingInt(Line::seq));
            List<String> out = new ArrayList<>();
            for (Line l : sorted) {
                out.add(l.text);
            }
            return out;
        }

        int start(Tree t) {
            return (int) positions.getStartPosition(cu, t);
        }

        int end(Tree t) {
            return (int) positions.getEndPosition(cu, t);
        }

        int[] range(int from, int to) {
            int[] a = text.pos(from);
            int[] b = text.pos(to);
            return new int[] {a[0], a[1], b[0], b[1]};
        }

        // ---- symbols ----

        String sym(Element e) {
            if (e == null) {
                return null;
            }
            String local = localSyms.get(e);
            if (local != null) {
                return local;
            }
            switch (e.getKind()) {
                case PACKAGE:
                    return ((PackageElement) e).getQualifiedName().toString();
                case CLASS: case INTERFACE: case ENUM: case RECORD: case ANNOTATION_TYPE:
                    return elements.getBinaryName((TypeElement) e).toString();
                case METHOD: case CONSTRUCTOR: case STATIC_INIT: case INSTANCE_INIT: {
                    ExecutableElement m = (ExecutableElement) e;
                    String owner = sym(m.getEnclosingElement());
                    if (owner == null) {
                        return null;
                    }
                    StringBuilder b = new StringBuilder(owner).append('#')
                        .append(m.getSimpleName()).append('(');
                    for (int i = 0; i < m.getParameters().size(); i++) {
                        if (i > 0) {
                            b.append(',');
                        }
                        b.append(types.erasure(m.getParameters().get(i).asType()));
                    }
                    return b.append(')').toString();
                }
                case FIELD: case ENUM_CONSTANT: {
                    String owner = sym(e.getEnclosingElement());
                    return owner == null ? null : owner + "#" + e.getSimpleName();
                }
                case TYPE_PARAMETER: {
                    String owner = sym(e.getEnclosingElement());
                    return owner == null ? null : owner + "<" + e.getSimpleName() + ">";
                }
                default:
                    return null;
            }
        }

        static String kindName(Element e) {
            return switch (e.getKind()) {
                case CLASS -> "class";
                case INTERFACE -> "interface";
                case ENUM -> "enum";
                case RECORD -> "record";
                case ANNOTATION_TYPE -> "annotation";
                case METHOD -> "method";
                case CONSTRUCTOR -> "constructor";
                case FIELD -> "field";
                case ENUM_CONSTANT -> "enum_constant";
                case PARAMETER -> "param";
                case TYPE_PARAMETER -> "type_param";
                case LOCAL_VARIABLE, EXCEPTION_PARAMETER, RESOURCE_VARIABLE, BINDING_VARIABLE -> "local";
                case PACKAGE -> "package";
                default -> e.getKind().toString().toLowerCase(Locale.ROOT);
            };
        }

        TypeElement outermost(Element e) {
            TypeElement found = null;
            for (Element c = e; c != null; c = c.getEnclosingElement()) {
                if (c instanceof TypeElement t) {
                    found = t;
                }
            }
            return found;
        }

        String origin(Element e) {
            TypeElement top = outermost(e);
            if (top == null || localSyms.containsKey(e)) {
                return "source";
            }
            if (trees.getPath(top) != null) {
                return "source";
            }
            ModuleElement m = elements.getModuleOf(top);
            String name = m == null ? "" : m.getQualifiedName().toString();
            return name.startsWith("java.") || name.startsWith("jdk.") ? "jdk" : "classpath";
        }

        String relOf(CompilationUnitTree unit) {
            Path p = Path.of(unit.getSourceFile().toUri()).toAbsolutePath().normalize();
            return p.startsWith(project) ? project.relativize(p).toString().replace('\\', '/') : p.toString();
        }

        String targetFile(Element e) {
            if (localSyms.containsKey(e)) {
                return rel;
            }
            TypeElement top = outermost(e);
            TreePath path = top == null ? null : trees.getPath(top);
            return path == null ? null : relOf(path.getCompilationUnit());
        }

        static String access(Element e) {
            Set<Modifier> m = e.getModifiers();
            if (m.contains(Modifier.PUBLIC)) {
                return "public";
            }
            if (m.contains(Modifier.PROTECTED)) {
                return "protected";
            }
            if (m.contains(Modifier.PRIVATE)) {
                return "private";
            }
            return "package";
        }

        String typeOf(Element e) {
            TypeMirror t = e instanceof ExecutableElement m ? m.getReturnType() : e.asType();
            return t == null ? null : t.toString();
        }

        String typeSym(Element e) {
            TypeMirror t = e instanceof ExecutableElement m ? m.getReturnType() : e.asType();
            if (t == null || t.getKind() != TypeKind.DECLARED) {
                return null;
            }
            Element te = types.asElement(types.erasure(t));
            return te instanceof TypeElement type ? elements.getBinaryName(type).toString() : null;
        }

        // ---- declarations ----

        /**
         * The offset of a declaration's name: javac's preferred position when the name
         * is there (a method, variable or type parameter), else the first identifier
         * token equal to it after the preferred position (a type's keyword), else after
         * the modifiers.
         */
        int nameAt(Tree node, String name) {
            int pref = ((JCTree) node).pos;
            if (text.identAt(pref, name)) {
                return pref;
            }
            int at = pref < 0 ? -1 : text.findIdent(pref, end(node), name);
            if (at < 0) {
                Tree mods = node instanceof ClassTree c ? c.getModifiers()
                    : node instanceof MethodTree m ? m.getModifiers()
                    : node instanceof VariableTree v ? v.getModifiers() : null;
                int from = mods == null || end(mods) < 0 ? start(node) : end(mods);
                at = text.findIdent(from, end(node), name);
            }
            return at;
        }

        void decl(Element e, Tree tree, String name, int nameAt) {
            if (e == null || nameAt < 0 || end(tree) < 0) {
                return;
            }
            String s = sym(e);
            String key = nameAt + ":" + name;
            if (s == null || !emittedDecls.add(key)) {
                return;
            }
            Element owner = e.getEnclosingElement();
            String ownerName = owner instanceof TypeElement t ? t.getQualifiedName().toString()
                : owner instanceof PackageElement p ? p.getQualifiedName().toString() : sym(owner);
            String kind = localKinds.getOrDefault(e, kindName(e));
            Json j = new Json("decl").str("file", rel).str("kind", kind).str("name", name)
                .str("owner", ownerName).str("sym", s)
                .arr("name_range", range(nameAt, nameAt + name.length()))
                .arr("range", range(start(tree), end(tree)))
                .str("access", access(e)).bool("static", e.getModifiers().contains(Modifier.STATIC))
                .bool("top", e instanceof TypeElement && owner instanceof PackageElement);
            if (e instanceof VariableElement || e instanceof ExecutableElement && e.getKind() == ElementKind.METHOD) {
                j.str("type", typeOf(e));
            }
            if (tree instanceof JCTree.JCVariableDecl v && v.declaredUsingVar()) {
                j.bool("var", true);
            }
            if (e instanceof ExecutableElement method && e.getKind() == ElementKind.METHOD && overridesAny(method)) {
                j.bool("overrides", true);
                List<Json> overridden = new ArrayList<>();
                for (ExecutableElement other : overridden(method)) {
                    overridden.add(Json.object().str("sym", sym(other)).str("origin", origin(other)));
                }
                if (!overridden.isEmpty()) {
                    j.objects("overridden", overridden);
                }
            }
            if (e instanceof ExecutableElement) {
                List<String> annotations = new ArrayList<>();
                for (AnnotationMirror a : e.getAnnotationMirrors()) {
                    if (a.getAnnotationType().asElement() instanceof TypeElement type) {
                        annotations.add(elements.getBinaryName(type).toString());
                    }
                }
                if (!annotations.isEmpty()) {
                    j.strs("annotations", annotations);
                }
            }
            emit(j, "decl", nameAt);
        }

        /**
         * Whether {@code method} overrides, implements or hides a method of a
         * supertype of its class, as javac decides it, with or without
         * {@code @Override}: a call to such a method may resolve to the
         * supertype's once the method's own signature changes.
         */
        boolean overridesAny(ExecutableElement method) {
            if (!(method.getEnclosingElement() instanceof TypeElement owner)) {
                return false;
            }
            for (ExecutableElement other : namesakes(owner, method)) {
                if (elements.overrides(method, other, owner) || elements.hides(method, other)) {
                    return true;
                }
            }
            return false;
        }

        /**
         * The methods of any supertype of its class that {@code method}
         * overrides or implements, as javac decides it: a rename of the
         * method renames them too, and refuses when one is a library's.
         */
        List<ExecutableElement> overridden(ExecutableElement method) {
            List<ExecutableElement> found = new ArrayList<>();
            if (method.getEnclosingElement() instanceof TypeElement owner) {
                for (ExecutableElement other : namesakes(owner, method)) {
                    if (elements.overrides(method, other, owner)) {
                        found.add(other);
                    }
                }
            }
            return found;
        }

        /** The methods named as {@code method} in every supertype of {@code owner}, each type once. */
        List<ExecutableElement> namesakes(TypeElement owner, ExecutableElement method) {
            List<ExecutableElement> found = new ArrayList<>();
            Set<Element> seen = new HashSet<>();
            List<TypeMirror> work = new ArrayList<>(types.directSupertypes(owner.asType()));
            while (!work.isEmpty()) {
                TypeMirror supertype = work.remove(work.size() - 1);
                if (!(types.asElement(supertype) instanceof TypeElement type) || !seen.add(type)) {
                    continue;
                }
                for (Element m : type.getEnclosedElements()) {
                    if (m instanceof ExecutableElement other && m.getKind() == ElementKind.METHOD
                            && other.getSimpleName().equals(method.getSimpleName())) {
                        found.add(other);
                    }
                }
                work.addAll(types.directSupertypes(supertype));
            }
            return found;
        }

        /**
         * Records the braces from open to the {@code }} at close as a block fact
         * of kind, owned by the construct starting at head, when they span lines.
         */
        void block(String kind, int open, int close, int head) {
            if (open < 0 || close <= open || head < 0 || head > open
                    || text.chars.charAt(open) != '{' || text.chars.charAt(close) != '}'
                    || text.pos(close)[0] == text.pos(open)[0]) {
                return;
            }
            emit(new Json("block").str("file", rel).str("kind", kind).arr("range", range(open, close + 1))
                .arr("head", text.pos(head)), "block", open);
        }

        @Override
        public Void visitBlock(BlockTree node, Void p) {
            Tree parent = getCurrentPath().getParentPath().getLeaf();
            if (!(parent instanceof MethodTree)) {
                boolean own = parent instanceof BlockTree || parent instanceof ClassTree
                    || parent instanceof IfTree i && i.getElseStatement() == node
                    || parent instanceof TryTree t && t.getFinallyBlock() == node;
                // javac starts a static initializer at its `static`.
                int open = node.isStatic() ? text.findBrace(start(node), end(node)) : start(node);
                block("block", open, end(node) - 1, own ? start(node) : start(parent));
            }
            return super.visitBlock(node, p);
        }

        // ---- comments ----

        /** Records every comment in the file, skipping literals and text blocks. */
        void comments() {
            String s = text.chars;
            int n = s.length();
            int i = 0;
            while (i < n) {
                char c = s.charAt(i);
                if (s.startsWith("//", i)) {
                    int end = i;
                    while (end < n && s.charAt(end) != '\n' && s.charAt(end) != '\r') {
                        end++;
                    }
                    comment("line", i, end, i + 2, end);
                    i = end;
                } else if (s.startsWith("/*", i)) {
                    int close = s.indexOf("*/", i + 2);
                    int end = close < 0 ? n : close + 2;
                    boolean doc = s.startsWith("/**", i) && !s.startsWith("/**/", i);
                    comment(doc ? "javadoc" : "block", i, end, i + (doc ? 3 : 2), close < 0 ? n : close);
                    i = end;
                } else if (c == '"' || c == '\'') {
                    i = literalEnd(i);
                } else {
                    i++;
                }
            }
        }

        /**
         * The offset just after the literal starting at i: a text block runs to
         * its closing {@code """}, a string or character literal to its closing
         * quote or the line's end, and a backslash escapes the next character.
         */
        int literalEnd(int i) {
            String s = text.chars;
            int n = s.length();
            if (s.startsWith("\"\"\"", i)) {
                int j = i + 3;
                while (j < n && !s.startsWith("\"\"\"", j)) {
                    j += s.charAt(j) == '\\' ? 2 : 1;
                }
                return Math.min(n, j + 3);
            }
            char quote = s.charAt(i);
            int j = i + 1;
            while (j < n && s.charAt(j) != quote && s.charAt(j) != '\n' && s.charAt(j) != '\r') {
                j += s.charAt(j) == '\\' ? 2 : 1;
            }
            return Math.min(n, j + 1);
        }

        /** Records the comment from start to end whose text runs from body to bodyEnd. */
        void comment(String kind, int start, int end, int body, int bodyEnd) {
            Json j = new Json("comment").str("file", rel).arr("range", range(start, end)).str("kind", kind)
                .strs("urls", urls(body, bodyEnd));
            int inside = firstWordEnd(body, bodyEnd);
            if (inside >= 0) {
                j.arr("inside", text.pos(inside));
            }
            emit(j, "comment", start);
        }

        /** The http and https URLs in [from, to), as the header comment states. */
        List<String> urls(int from, int to) {
            String s = text.chars;
            List<String> out = new ArrayList<>();
            int i = from;
            while (i < to) {
                int http = s.indexOf("http://", i);
                int https = s.indexOf("https://", i);
                int at = http < 0 ? https : https < 0 ? http : Math.min(http, https);
                if (at < 0 || at >= to) {
                    break;
                }
                int j = at;
                while (j < to && !Character.isWhitespace(s.charAt(j)) && "<>\"'`".indexOf(s.charAt(j)) < 0) {
                    j++;
                }
                String url = trimUrl(s.substring(at, j));
                boolean word = at > from && Character.isLetterOrDigit(s.charAt(at - 1));
                if (!word && url.length() > url.indexOf("//") + 2) {
                    out.add(url);
                }
                i = j;
            }
            return out;
        }

        /** A URL without trailing punctuation or an unbalanced closing bracket. */
        static String trimUrl(String url) {
            String u = url;
            while (!u.isEmpty()) {
                char last = u.charAt(u.length() - 1);
                boolean unbalanced = last == ')' && count(u, '(') < count(u, ')')
                    || last == ']' && count(u, '[') < count(u, ']');
                if (".,;:!?".indexOf(last) >= 0 || unbalanced) {
                    u = u.substring(0, u.length() - 1);
                } else {
                    break;
                }
            }
            return u;
        }

        static int count(String s, char c) {
            int n = 0;
            for (int i = 0; i < s.length(); i++) {
                if (s.charAt(i) == c) {
                    n++;
                }
            }
            return n;
        }

        /** The end of the comment's first word as the header comment states, or -1. */
        int firstWordEnd(int from, int to) {
            String s = text.chars;
            int openBrace = 0;
            int openAngle = 0;
            boolean marked = false;
            for (int i = from; i < to; i++) {
                char c = s.charAt(i);
                switch (c) {
                    case '{' -> openBrace++;
                    case '}' -> openBrace = Math.max(0, openBrace - 1);
                    case '<' -> openAngle++;
                    case '>' -> openAngle = Math.max(0, openAngle - 1);
                    case '@', '#' -> marked = true;
                    case '\n', '\r' -> marked = false;
                    default -> { }
                }
                if (c == ' ' && openBrace == 0 && openAngle == 0 && !marked) {
                    int j = i + 1;
                    while (j < to && Character.isLetter(s.charAt(j))) {
                        j++;
                    }
                    boolean ends = j >= to || !Character.isJavaIdentifierPart(s.charAt(j));
                    if (j - i - 1 >= 2 && ends) {
                        return j;
                    }
                }
            }
            return -1;
        }

        @Override
        public Void visitPackage(PackageTree node, Void p) {
            return null;
        }

        @Override
        public Void visitImport(ImportTree node, Void p) {
            Tree id = node.getQualifiedIdentifier();
            if (id instanceof MemberSelectTree select && !select.getIdentifier().contentEquals("*")) {
                String name = select.getIdentifier().toString();
                int at = end(select) - name.length();
                if (text.identAt(at, name)) {
                    TreePath selectPath = new TreePath(getCurrentPath(), select);
                    Element e = trees.getElement(selectPath);
                    TypeElement type = e instanceof TypeElement t ? t : null;
                    if (node.isStatic() && type == null) {
                        Element owner = trees.getElement(new TreePath(selectPath, select.getExpression()));
                        type = owner instanceof TypeElement t ? t : null;
                    }
                    Json j = new Json("import").str("file", rel).str("name", id.toString())
                        .bool("static", node.isStatic()).arr("range", range(at, at + name.length()))
                        .str("sym", type == null ? null : elements.getBinaryName(type).toString());
                    List<Json> named = importedTypes(new TreePath(getCurrentPath(), id));
                    if (!named.isEmpty()) {
                        j.objects("types", named);
                    }
                    emit(j, "import", at);
                }
            }
            return null;
        }

        /** Each identifier of the imported name at path that names a type, in source order. */
        List<Json> importedTypes(TreePath path) {
            List<Json> found = new ArrayList<>();
            TreePath at = path;
            while (at != null) {
                Tree leaf = at.getLeaf();
                String name;
                int from;
                TreePath next;
                if (leaf instanceof MemberSelectTree select) {
                    name = select.getIdentifier().toString();
                    from = end(select) - name.length();
                    next = new TreePath(at, select.getExpression());
                } else if (leaf instanceof IdentifierTree ident) {
                    name = ident.getName().toString();
                    from = start(ident);
                    next = null;
                } else {
                    break;
                }
                if (text.identAt(from, name) && trees.getElement(at) instanceof TypeElement type) {
                    found.add(0, Json.object().str("sym", elements.getBinaryName(type).toString())
                        .arr("range", range(from, from + name.length())));
                }
                at = next;
            }
            return found;
        }

        @Override
        public Void visitClass(ClassTree node, Void p) {
            Element e = trees.getElement(getCurrentPath());
            String name = node.getSimpleName().toString();
            if (e instanceof TypeElement type && !name.isEmpty()) {
                int at = nameAt(node, name);
                decl(e, node, name, at);
                docTags();
                if (at >= 0) {
                    List<String> supers = new ArrayList<>();
                    for (TypeMirror s : types.directSupertypes(type.asType())) {
                        Element se = types.asElement(types.erasure(s));
                        if (se instanceof TypeElement st) {
                            String bn = elements.getBinaryName(st).toString();
                            if (!(type.getKind().isInterface() && bn.equals("java.lang.Object"))) {
                                supers.add(bn);
                            }
                        }
                    }
                    int close = end(node) - 1;
                    block("type", text.findBrace(at + name.length(), close + 1), close, start(node));
                    emit(new Json("super").str("file", rel).str("sym", sym(e)).str("name", name)
                        .str("kind", kindName(e)).arr("name_range", range(at, at + name.length()))
                        .strs("supers", supers).arr("body_end", text.pos(Math.max(close, at)))
                        .strs("overridable", overridable(type)), "super", at);
                }
            } else if (e instanceof TypeElement && getCurrentPath().getParentPath().getLeaf() instanceof NewClassTree n
                    && end(n.getIdentifier()) >= 0) {
                int close = end(node) - 1;
                block("type", text.findBrace(end(n.getIdentifier()), close + 1), close, start(n));
            }
            return super.visitClass(node, p);
        }

        Set<String> overridable(TypeElement type) {
            Set<String> names = new TreeSet<>();
            PackageElement pkg = elements.getPackageOf(type);
            for (Element m : elements.getAllMembers(type)) {
                if (m.getKind() != ElementKind.METHOD || m.getEnclosingElement().equals(type)) {
                    continue;
                }
                Set<Modifier> mods = m.getModifiers();
                if (mods.contains(Modifier.STATIC) || mods.contains(Modifier.FINAL) || mods.contains(Modifier.PRIVATE)) {
                    continue;
                }
                boolean visible = mods.contains(Modifier.PUBLIC) || mods.contains(Modifier.PROTECTED)
                    || elements.getPackageOf(m).equals(pkg);
                if (visible) {
                    names.add(m.getSimpleName().toString());
                }
            }
            return names;
        }

        @Override
        public Void visitMethod(MethodTree node, Void p) {
            Element e = trees.getElement(getCurrentPath());
            if (e != null && elements.getOrigin(e) == Elements.Origin.EXPLICIT && start(node) >= 0) {
                boolean ctor = e.getKind() == ElementKind.CONSTRUCTOR;
                String name = ctor ? e.getEnclosingElement().getSimpleName().toString() : node.getName().toString();
                int at = nameAt(node, name);
                decl(e, node, name, at);
                docTags();
                BlockTree body = node.getBody();
                if (body != null) {
                    block("method", start(body), end(body) - 1, start(node));
                }
                if (body != null && !body.getStatements().isEmpty()) {
                    scan(node.getModifiers(), p);
                    scan(node.getReturnType(), p);
                    scan(node.getTypeParameters(), p);
                    scan(node.getParameters(), p);
                    scan(node.getReceiverParameter(), p);
                    scan(node.getThrows(), p);
                    scan(node.getDefaultValue(), p);
                    TreePath bodyPath = new TreePath(getCurrentPath(), body);
                    List<? extends StatementTree> statements = body.getStatements();
                    StatementTree last = statements.get(statements.size() - 1);
                    for (StatementTree s : statements) {
                        // javac gives the implicit super() call of an empty
                        // constructor body the body's own start, in front of
                        // its brace, which is no statement start.
                        if (s == last && start(s) != start(body)) {
                            scopeFact(new TreePath(bodyPath, s));
                        }
                        scan(new TreePath(bodyPath, s), p);
                    }
                    return null;
                }
            }
            return super.visitMethod(node, p);
        }

        void scopeFact(TreePath path) {
            int at = start(path.getLeaf());
            if (at < 0) {
                return;
            }
            Scope scope;
            try {
                scope = trees.getScope(path);
            } catch (RuntimeException ex) {
                return;
            }
            Set<String> locals = new TreeSet<>();
            Set<String> fields = new TreeSet<>();
            for (Scope s = scope; s != null && s.getEnclosingClass() != null; s = s.getEnclosingScope()) {
                for (Element e : s.getLocalElements()) {
                    String name = e.getSimpleName().toString();
                    if (name.equals("this") || name.equals("super")) {
                        continue;
                    }
                    switch (e.getKind()) {
                        case LOCAL_VARIABLE, PARAMETER, EXCEPTION_PARAMETER, RESOURCE_VARIABLE, BINDING_VARIABLE ->
                            locals.add(name);
                        default -> { }
                    }
                }
            }
            for (TypeElement c = scope.getEnclosingClass(); c != null; c = enclosingType(c)) {
                DeclaredType site = (DeclaredType) types.erasure(c.asType());
                for (Element m : elements.getAllMembers(c)) {
                    if ((m.getKind() == ElementKind.FIELD || m.getKind() == ElementKind.ENUM_CONSTANT)
                            && trees.isAccessible(scope, m, site)) {
                        fields.add(m.getSimpleName().toString());
                    }
                }
            }
            emit(new Json("scope").str("file", rel).arr("pos", text.pos(at)).strs("locals", locals)
                .strs("fields", fields), "scope", at);
        }

        static TypeElement enclosingType(Element e) {
            for (Element c = e.getEnclosingElement(); c != null; c = c.getEnclosingElement()) {
                if (c instanceof TypeElement t) {
                    return t;
                }
            }
            return null;
        }

        @Override
        public Void visitVariable(VariableTree node, Void p) {
            Element e = trees.getElement(getCurrentPath());
            if (e != null) {
                String name = node.getName().toString();
                ElementKind k = e.getKind();
                boolean local = k == ElementKind.PARAMETER || k == ElementKind.LOCAL_VARIABLE
                    || k == ElementKind.EXCEPTION_PARAMETER || k == ElementKind.RESOURCE_VARIABLE
                    || k == ElementKind.BINDING_VARIABLE;
                int at = nameAt(node, name);
                if (local && at >= 0) {
                    int[] pos = text.pos(at);
                    localSyms.put(e, "local:" + rel + ":" + pos[0] + ":" + pos[1]);
                    Tree parent = getCurrentPath().getParentPath().getLeaf();
                    if (parent instanceof LambdaExpressionTree
                            && ((JCTree.JCLambda) parent).paramKind == JCTree.JCLambda.ParameterKind.IMPLICIT) {
                        localKinds.put(e, "lambda_param");
                    }
                }
                if (!name.isEmpty() && !name.equals("_")) {
                    decl(e, node, name, at);
                }
                if (k == ElementKind.FIELD || k == ElementKind.ENUM_CONSTANT) {
                    docTags();
                }
            }
            return super.visitVariable(node, p);
        }

        @Override
        public Void visitTypeParameter(TypeParameterTree node, Void p) {
            Element e = trees.getElement(getCurrentPath());
            if (e != null) {
                String name = node.getName().toString();
                decl(e, node, name, nameAt(node, name));
            }
            return super.visitTypeParameter(node, p);
        }

        void docTags() {
            DocCommentTree doc = trees.getDocCommentTree(getCurrentPath());
            if (doc == null) {
                return;
            }
            DocSourcePositions docPositions = trees.getSourcePositions();
            for (DocTree tag : doc.getBlockTags()) {
                if (tag instanceof BlockTagTree block) {
                    int at = (int) docPositions.getStartPosition(cu, doc, tag);
                    if (at >= 0 && at < text.chars.length() && text.chars.charAt(at) == '@') {
                        emit(new Json("tag").str("file", rel).arr("at", text.pos(at))
                            .str("name", block.getTagName()), "tag", at);
                    }
                }
            }
        }

        // ---- labels ----

        /** A statement label being scanned and the uses found so far. */
        static final class LabelFact {
            final String name;
            final List<int[]> uses = new ArrayList<>();

            LabelFact(String name) {
                this.name = name;
            }
        }

        @Override
        public Void visitLabeledStatement(LabeledStatementTree node, Void p) {
            String name = node.getLabel().toString();
            int at = start(node);
            if (at < 0 || !text.identAt(at, name)) {
                return super.visitLabeledStatement(node, p);
            }
            LabelFact label = new LabelFact(name);
            labels.push(label);
            try {
                super.visitLabeledStatement(node, p);
            } finally {
                labels.pop();
            }
            emit(new Json("label").str("file", rel).str("name", name)
                .arr("name_range", range(at, at + name.length())).ranges("uses", label.uses), "label", at);
            return null;
        }

        @Override
        public Void visitBreak(BreakTree node, Void p) {
            labelUse(node, node.getLabel() == null ? null : node.getLabel().toString());
            return super.visitBreak(node, p);
        }

        @Override
        public Void visitContinue(ContinueTree node, Void p) {
            labelUse(node, node.getLabel() == null ? null : node.getLabel().toString());
            return super.visitContinue(node, p);
        }

        /** Records the label name in statement node as a use of the innermost label so named. */
        void labelUse(Tree node, String name) {
            if (name == null || start(node) < 0) {
                return;
            }
            int at = text.findIdent(start(node), end(node), name);
            if (at < 0) {
                return;
            }
            for (LabelFact label : labels) {
                if (label.name.equals(name)) {
                    label.uses.add(range(at, at + name.length()));
                    return;
                }
            }
        }

        // ---- references ----

        void ref(Element e, int at, String name, boolean qualified, String ctx) {
            if (e == null || at < 0 || e.getKind() == ElementKind.PACKAGE || e.getKind() == ElementKind.MODULE
                    || name.equals("this") || name.equals("super") || name.equals("class")) {
                return;
            }
            String s = sym(e);
            if (s == null) {
                return;
            }
            String origin = origin(e);
            TypeElement top = outermost(e);
            Json j = new Json("ref").str("file", rel).arr("range", range(at, at + name.length()))
                .str("name", name).str("sym", s)
                .str("target_kind", localKinds.getOrDefault(e, kindName(e))).str("origin", origin)
                .str("target_file", origin.equals("source") ? targetFile(e) : null)
                .str("class", top == null ? null : elements.getBinaryName(top).toString());
            if (!(e instanceof TypeElement)) {
                j.str("type", typeOf(e)).str("type_sym", typeSym(e));
            }
            emit(j.bool("qualified", qualified).str("ctx", ctx), "ref", at);
        }

        String ctx() {
            TreePath parent = getCurrentPath().getParentPath();
            Tree leaf = parent == null ? null : parent.getLeaf();
            if (leaf instanceof ParameterizedTypeTree && parent.getParentPath() != null) {
                leaf = parent.getParentPath().getLeaf();
            }
            if (leaf instanceof AnnotationTree a && a.getAnnotationType() == getCurrentPath().getLeaf()) {
                return "annotation";
            }
            if (leaf instanceof NewClassTree) {
                return "new";
            }
            return "other";
        }

        @Override
        public Void visitIdentifier(IdentifierTree node, Void p) {
            String name = node.getName().toString();
            int at = start(node);
            if (text.identAt(at, name)) {
                ref(trees.getElement(getCurrentPath()), at, name, false, ctx());
            }
            return super.visitIdentifier(node, p);
        }

        @Override
        public Void visitMemberSelect(MemberSelectTree node, Void p) {
            String name = node.getIdentifier().toString();
            int at = end(node) - name.length();
            if (!text.identAt(at, name)) {
                at = text.findIdent(end(node.getExpression()), end(node), name);
            }
            if (at >= 0) {
                Element e = trees.getElement(getCurrentPath());
                ref(e, at, name, true, ctx());
                int dot = text.afterTokenBefore(at, ".", end(node.getExpression()));
                if (dot >= 0 && !name.equals("class") && !name.equals("this") && !name.equals("super")) {
                    TreePath receiver = new TreePath(getCurrentPath(), node.getExpression());
                    select(receiver, dot, name, at, false);
                }
            }
            return super.visitMemberSelect(node, p);
        }

        @Override
        public Void visitMemberReference(MemberReferenceTree node, Void p) {
            boolean ctor = node.getName().contentEquals("<init>");
            String name = ctor ? "new" : node.getName().toString();
            int at = end(node) - name.length();
            if (text.identAt(at, name)) {
                if (!ctor) {
                    ref(trees.getElement(getCurrentPath()), at, name, true, "other");
                }
                int colons = text.afterTokenBefore(at, "::", end(node.getQualifierExpression()));
                if (colons >= 0) {
                    select(new TreePath(getCurrentPath(), node.getQualifierExpression()), colons, name, at, true);
                }
            }
            return super.visitMemberReference(node, p);
        }

        void select(TreePath receiver, int after, String name, int nameAt, boolean methodRef) {
            Element re = trees.getElement(receiver);
            if (re != null && (re.getKind() == ElementKind.PACKAGE || re.getKind() == ElementKind.MODULE)) {
                return;
            }
            boolean isStatic = re instanceof TypeElement && !(receiver.getLeaf() instanceof MethodInvocationTree)
                && !(receiver.getLeaf() instanceof NewClassTree);
            TypeMirror type = isStatic ? re.asType() : trees.getTypeMirror(receiver);
            if (type == null || type.getKind() == TypeKind.ERROR || type.getKind().isPrimitive()
                    || type.getKind() == TypeKind.PACKAGE || type.getKind() == TypeKind.NONE) {
                return;
            }
            TypeMirror erased = types.erasure(type);
            Set<String> members = new TreeSet<>();
            Scope scope = classScope(receiver);
            if (scope == null) {
                return;
            }
            TypeElement site;
            if (erased instanceof ArrayType) {
                if (!methodRef) {
                    members.add("length");
                }
                members.add("clone");
                site = elements.getTypeElement("java.lang.Object");
            } else {
                site = types.asElement(erased) instanceof TypeElement t ? t : null;
            }
            if (site == null) {
                return;
            }
            DeclaredType siteType = (DeclaredType) types.erasure(site.asType());
            for (Element m : elements.getAllMembers(site)) {
                ElementKind k = m.getKind();
                boolean member = methodRef ? k == ElementKind.METHOD
                    : k == ElementKind.METHOD || k == ElementKind.FIELD || k == ElementKind.ENUM_CONSTANT
                        || (isStatic && (k.isClass() || k.isInterface()));
                if (!member || (isStatic && !methodRef && !m.getModifiers().contains(Modifier.STATIC))) {
                    continue;
                }
                if (trees.isAccessible(scope, m, siteType)) {
                    members.add(m.getSimpleName().toString());
                }
            }
            String receiverKind;
            if (isStatic) {
                receiverKind = "type";
            } else if (receiver.getLeaf() instanceof MethodInvocationTree) {
                receiverKind = "call";
            } else if (receiver.getLeaf() instanceof NewClassTree) {
                receiverKind = "new";
            } else if (re != null && receiver.getLeaf() instanceof IdentifierTree id
                    && !id.getName().contentEquals("this") && !id.getName().contentEquals("super")) {
                String k = localKinds.getOrDefault(re, kindName(re));
                receiverKind = switch (k) {
                    case "local", "param", "lambda_param", "field" -> k;
                    default -> "other";
                };
            } else {
                receiverKind = "other";
            }
            emit(new Json("select").str("file", rel).arr("pos", text.pos(after))
                .str("kind", methodRef ? "method_ref" : isStatic ? "static" : "member")
                .str("receiver", type.toString()).str("receiver_kind", receiverKind).str("name", name)
                .arr("name_range", range(nameAt, nameAt + name.length())).strs("members", members), "select", after);
        }

        /** The scope of the innermost class enclosing path, computed once per class. */
        Scope classScope(TreePath path) {
            TreePath c = path;
            while (c != null && !(c.getLeaf() instanceof ClassTree)) {
                c = c.getParentPath();
            }
            Tree key = c == null ? cu : c.getLeaf();
            if (classScopes.containsKey(key)) {
                return classScopes.get(key);
            }
            Scope scope;
            try {
                scope = trees.getScope(path);
            } catch (RuntimeException ex) {
                scope = null;
            }
            classScopes.put(key, scope);
            return scope;
        }

        // ---- calls ----

        @Override
        public Void visitMethodInvocation(MethodInvocationTree node, Void p) {
            ExpressionTree select = node.getMethodSelect();
            TreePath selectPath = new TreePath(getCurrentPath(), select);
            Element callee = trees.getElement(selectPath);
            String name = select instanceof MemberSelectTree ms ? ms.getIdentifier().toString()
                : select instanceof IdentifierTree id ? id.getName().toString() : null;
            if (callee instanceof ExecutableElement && name != null) {
                int at = select instanceof MemberSelectTree ? end(select) - name.length() : start(select);
                if (!text.identAt(at, name) && select instanceof MemberSelectTree ms) {
                    at = text.findIdent(end(ms.getExpression()), end(select), name);
                }
                call(callee, at, name, "call", end(select), node.getArguments());
            }
            return super.visitMethodInvocation(node, p);
        }

        @Override
        public Void visitNewClass(NewClassTree node, Void p) {
            Element ctor = ((JCTree.JCNewClass) node).constructor;
            Tree id = node.getIdentifier();
            if (id instanceof ParameterizedTypeTree pt) {
                id = pt.getType();
            }
            String name = id instanceof MemberSelectTree ms ? ms.getIdentifier().toString()
                : id instanceof IdentifierTree it ? it.getName().toString() : null;
            if (ctor instanceof ExecutableElement && name != null) {
                int at = id instanceof MemberSelectTree ? end(id) - name.length() : start(id);
                call(ctor, at, name, "new", end(node.getIdentifier()), node.getArguments());
            }
            return super.visitNewClass(node, p);
        }

        void call(Element callee, int at, String name, String ctx, int afterName, List<? extends ExpressionTree> arguments) {
            if (at < 0 || !text.identAt(at, name)) {
                return;
            }
            String caller = null;
            for (TreePath c = getCurrentPath(); c != null; c = c.getParentPath()) {
                Tree leaf = c.getLeaf();
                if (leaf instanceof MethodTree || leaf instanceof ClassTree) {
                    caller = sym(trees.getElement(c));
                    break;
                }
            }
            int paren = text.skipTrivia(afterName, text.chars.length());
            List<int[]> args = new ArrayList<>();
            for (ExpressionTree a : arguments) {
                int s = start(a);
                if (s >= 0) {
                    args.add(text.pos(s));
                }
            }
            TypeElement owner = callee.getEnclosingElement() instanceof TypeElement t ? t : null;
            int overloads = 0;
            if (owner != null) {
                for (Element m : elements.getAllMembers(owner)) {
                    if (m.getKind() == callee.getKind() && m.getSimpleName().equals(callee.getSimpleName())) {
                        overloads++;
                    }
                }
            }
            String origin = origin(callee);
            Json j = new Json("call").str("file", rel).arr("range", range(at, at + name.length()))
                .str("caller", caller).str("callee", sym(callee)).str("callee_kind", kindName(callee))
                .str("callee_file", origin.equals("source") ? targetFile(callee) : null)
                .str("name", name).str("ctx", ctx);
            if (paren < text.chars.length() && text.chars.charAt(paren) == '(') {
                j.arr("paren", text.pos(paren + 1));
            }
            emit(j.positions("args", args).num("overloads", overloads), "call", at);
        }

        @Override
        public Void visitLiteral(LiteralTree node, Void p) {
            if (node.getKind() == Tree.Kind.STRING_LITERAL && start(node) >= 0 && end(node) > start(node) + 1) {
                emit(new Json("lit").str("file", rel).arr("range", range(start(node), end(node))), "lit", start(node));
            }
            return super.visitLiteral(node, p);
        }
    }

    // ---- the project model ----

    /** The parts of `.vlie/project.json` the compile reads. */
    static final class Model {
        final Path project;
        final Map<String, Map<String, Object>> modules = new LinkedHashMap<>();
        final List<Object> pool;

        Model(Path project, Map<String, Object> json) {
            this.project = project;
            this.pool = list(json.get("jar_pool"));
            for (Object m : list(json.get("modules"))) {
                Map<String, Object> module = map(m);
                modules.put(str(module.get("id")), module);
            }
        }

        static Model load(Path project) throws IOException {
            Path file = project.resolve(".vlie/project.json");
            if (!Files.isRegularFile(file)) {
                fail("project " + project.getFileName() + ": no .vlie/project.json; run `vlie sync` first");
            }
            Object json = new JsonReader(Files.readString(file)).value();
            return new Model(project, map(json));
        }

        @SuppressWarnings("unchecked")
        static Map<String, Object> map(Object o) {
            return o instanceof Map<?, ?> m ? (Map<String, Object>) m : Map.of();
        }

        @SuppressWarnings("unchecked")
        static List<Object> list(Object o) {
            return o instanceof List<?> l ? (List<Object>) l : List.of();
        }

        static String str(Object o) {
            return o instanceof String s ? s : null;
        }

        static String scopeOf(Map<String, Object> dep) {
            String s = str(dep.get("scope"));
            return s == null ? "compile" : s;
        }

        Path resolve(Map<String, Object> module, String path) {
            Path p = Path.of(path);
            return (p.isAbsolute() ? p : project.resolve(p)).normalize();
        }

        /** The module's compilations, as `ModuleConfig::effective_compilations` derives them. */
        List<Map<String, Object>> compilationsOf(Map<String, Object> module) {
            List<Object> named = list(module.get("compilations"));
            List<Map<String, Object>> out = new ArrayList<>();
            if (!named.isEmpty()) {
                for (Object c : named) {
                    out.add(map(c));
                }
                return out;
            }
            Set<String> scopes = new LinkedHashSet<>();
            for (Object d : list(module.get("dependencies"))) {
                scopes.add(scopeOf(map(d)));
            }
            for (Object d : list(module.get("dependency_refs"))) {
                scopes.add(scopeOf(map(d)));
            }
            for (Object d : list(module.get("module_deps"))) {
                scopes.add(scopeOf(map(d)));
            }
            List<Object> mainRoots = new ArrayList<>();
            List<Object> testRoots = new ArrayList<>();
            for (Object r : list(module.get("source_roots"))) {
                Map<String, Object> root = map(r);
                if (root.get("language") == null) {
                    continue;
                }
                ("test".equals(str(root.get("kind"))) ? testRoots : mainRoots).add(root.get("path"));
            }
            List<Object> mainScopes = new ArrayList<>(scopes);
            mainScopes.remove("test");
            if (!mainRoots.isEmpty()) {
                out.add(Map.of("name", "main", "source_roots", mainRoots, "scopes", mainScopes, "depends_on", List.of()));
            }
            if (!testRoots.isEmpty()) {
                out.add(Map.of("name", "test", "source_roots", testRoots, "scopes", new ArrayList<>(scopes),
                    "depends_on", mainRoots.isEmpty() ? List.of() : List.of("main")));
            }
            return out;
        }

        Map<String, Object> compilation(Map<String, Object> module, String name) {
            for (Map<String, Object> c : compilationsOf(module)) {
                if (name.equals(str(c.get("name")))) {
                    return c;
                }
            }
            return null;
        }

        /** Whether the root named by path is a Java root. */
        boolean javaRoot(Map<String, Object> module, String path) {
            for (Object r : list(module.get("source_roots"))) {
                Map<String, Object> root = map(r);
                if (path.equals(str(root.get("path")))) {
                    return "java".equals(str(root.get("language")));
                }
            }
            return true;
        }

        List<Path> roots(Map<String, Object> module, Map<String, Object> compilation) {
            List<Path> roots = new ArrayList<>();
            for (Object r : list(compilation.get("source_roots"))) {
                String path = str(r);
                if (path != null && javaRoot(module, path)) {
                    roots.add(resolve(module, path));
                }
            }
            return roots;
        }

        List<Path> archives(Map<String, Object> module, Map<String, Object> compilation) {
            Set<String> scopes = new HashSet<>();
            for (Object s : list(compilation.get("scopes"))) {
                scopes.add(str(s));
            }
            List<Path> out = new ArrayList<>();
            for (Object d : list(module.get("dependencies"))) {
                Map<String, Object> dep = map(d);
                if (scopes.contains(scopeOf(dep)) && str(dep.get("path")) != null) {
                    out.add(Path.of(str(dep.get("path"))));
                }
            }
            for (Object d : list(module.get("dependency_refs"))) {
                Map<String, Object> ref = map(d);
                if (scopes.contains(scopeOf(ref)) && ref.get("ref") instanceof Number n && n.intValue() < pool.size()) {
                    String path = str(map(pool.get(n.intValue())).get("path"));
                    if (path != null) {
                        out.add(Path.of(path));
                    }
                }
            }
            return out;
        }

        /** Adds the roots and archives of every compilation `compilation` depends on, transitively. */
        void dependencies(Map<String, Object> module, Map<String, Object> compilation, Set<String> seen,
                Set<Path> sourcepath, Set<Path> classpath) {
            Set<String> scopes = new HashSet<>();
            for (Object s : list(compilation.get("scopes"))) {
                scopes.add(str(s));
            }
            List<Object[]> next = new ArrayList<>();
            for (Object d : list(compilation.get("depends_on"))) {
                next.add(new Object[] {module, str(d)});
            }
            for (Object d : list(module.get("module_deps"))) {
                Map<String, Object> dep = map(d);
                Map<String, Object> target = modules.get(str(dep.get("id")));
                if (target != null && scopes.contains(scopeOf(dep))) {
                    String c = str(dep.get("compilation"));
                    next.add(new Object[] {target, c == null ? "main" : c});
                }
            }
            for (Object[] n : next) {
                @SuppressWarnings("unchecked")
                Map<String, Object> m = (Map<String, Object>) n[0];
                String key = str(m.get("id")) + "/" + n[1];
                Map<String, Object> c = n[1] == null ? null : compilation(m, (String) n[1]);
                if (c == null || !seen.add(key)) {
                    continue;
                }
                sourcepath.addAll(roots(m, c));
                classpath.addAll(archives(m, c));
                dependencies(m, c, seen, sourcepath, classpath);
            }
        }

        List<String> options(Map<String, Object> module, Map<String, Object> compilation) {
            Map<String, Object> compiler = map(module.get("compiler"));
            Object release = compilation.get("java_release");
            Object source = compilation.get("java_source");
            if (release == null && source == null) {
                release = compiler.get("java_release");
                source = compiler.get("java_source");
            }
            List<String> args = new ArrayList<>();
            for (Object a : list(compilation.containsKey("java_compiler_args")
                    ? compilation.get("java_compiler_args") : compiler.get("java_compiler_args"))) {
                args.add(str(a));
            }
            List<String> options = new ArrayList<>(List.of("-proc:none", "-encoding", "UTF-8",
                "-XDshould-stop.ifError=FLOW", "-XDshould-stop.ifNoError=FLOW", "-Xlint:none", "-Xmaxerrs", "100000",
                "-Xmaxwarns", "100000"));
            if (release instanceof Number n) {
                options.add("--release");
                options.add(String.valueOf(n.intValue()));
            } else if (source instanceof Number n) {
                options.add("--source");
                options.add(String.valueOf(n.intValue()));
            }
            if (args.contains("--enable-preview")) {
                options.add("--enable-preview");
            }
            return options;
        }

        /** Every compilation of every module, its files assigned and numbered in path order. */
        List<Unit> compilations() throws IOException {
            List<Unit> units = new ArrayList<>();
            Set<Path> claimed = new HashSet<>();
            List<Source> all = new ArrayList<>();
            for (Map<String, Object> module : modules.values()) {
                for (Map<String, Object> c : compilationsOf(module)) {
                    Set<Path> sourcepath = new LinkedHashSet<>();
                    Set<Path> classpath = new LinkedHashSet<>(archives(module, c));
                    Set<String> seen = new HashSet<>();
                    seen.add(str(module.get("id")) + "/" + str(c.get("name")));
                    dependencies(module, c, seen, sourcepath, classpath);
                    List<Path> roots = roots(module, c);
                    sourcepath.removeAll(roots);
                    classpath.removeIf(p -> !Files.exists(p));
                    sourcepath.removeIf(p -> !Files.isDirectory(p));
                    Unit unit = new Unit(str(module.get("id")), str(c.get("name")), new ArrayList<>(classpath),
                        new ArrayList<>(sourcepath), options(module, c));
                    for (Path root : roots) {
                        if (!Files.isDirectory(root)) {
                            continue;
                        }
                        List<Path> found;
                        try (Stream<Path> walk = Files.walk(root)) {
                            found = walk.filter(p -> p.toString().endsWith(".java") && Files.isRegularFile(p)
                                && !p.getFileName().toString().equals("module-info.java")).sorted().toList();
                        }
                        for (Path f : found) {
                            if (claimed.add(f.toRealPath())) {
                                Path abs = f.toAbsolutePath().normalize();
                                String rel = abs.startsWith(project)
                                    ? project.relativize(abs).toString().replace('\\', '/') : abs.toString();
                                Source s = new Source(abs, rel, null);
                                unit.files.add(s);
                                all.add(s);
                            }
                        }
                    }
                    units.add(unit);
                }
            }
            all.sort(Comparator.comparing(Source::rel));
            Map<Source, String> parts = new IdentityHashMap<>();
            for (int i = 0; i < all.size(); i++) {
                parts.put(all.get(i), String.format(Locale.ROOT, "%08d.jsonl", i));
            }
            for (Unit unit : units) {
                unit.files.replaceAll(s -> new Source(s.path, s.rel, parts.get(s)));
            }
            return units;
        }
    }

    /** A minimal JSON reader: objects, arrays, strings, numbers, booleans and null. */
    static final class JsonReader {
        private final String s;
        private int i;

        JsonReader(String s) {
            this.s = s;
        }

        Object value() {
            ws();
            if (i >= s.length()) {
                throw new IllegalArgumentException("unexpected end of project.json");
            }
            char c = s.charAt(i);
            switch (c) {
                case '{': {
                    i++;
                    Map<String, Object> m = new LinkedHashMap<>();
                    ws();
                    if (s.charAt(i) == '}') {
                        i++;
                        return m;
                    }
                    while (true) {
                        ws();
                        String key = string();
                        ws();
                        expect(':');
                        m.put(key, value());
                        ws();
                        if (s.charAt(i) == ',') {
                            i++;
                        } else {
                            expect('}');
                            return m;
                        }
                    }
                }
                case '[': {
                    i++;
                    List<Object> l = new ArrayList<>();
                    ws();
                    if (s.charAt(i) == ']') {
                        i++;
                        return l;
                    }
                    while (true) {
                        l.add(value());
                        ws();
                        if (s.charAt(i) == ',') {
                            i++;
                        } else {
                            expect(']');
                            return l;
                        }
                    }
                }
                case '"':
                    return string();
                case 't':
                    i += 4;
                    return Boolean.TRUE;
                case 'f':
                    i += 5;
                    return Boolean.FALSE;
                case 'n':
                    i += 4;
                    return null;
                default: {
                    int start = i;
                    while (i < s.length() && "+-0123456789.eE".indexOf(s.charAt(i)) >= 0) {
                        i++;
                    }
                    String n = s.substring(start, i);
                    if (n.isEmpty()) {
                        throw new IllegalArgumentException("bad JSON at offset " + start);
                    }
                    return n.contains(".") || n.contains("e") || n.contains("E") ? (Object) Double.parseDouble(n)
                        : (Object) Long.parseLong(n);
                }
            }
        }

        private String string() {
            expect('"');
            StringBuilder b = new StringBuilder();
            while (s.charAt(i) != '"') {
                char c = s.charAt(i++);
                if (c == '\\') {
                    char e = s.charAt(i++);
                    switch (e) {
                        case 'n' -> b.append('\n');
                        case 't' -> b.append('\t');
                        case 'r' -> b.append('\r');
                        case 'b' -> b.append('\b');
                        case 'f' -> b.append('\f');
                        case 'u' -> {
                            b.append((char) Integer.parseInt(s.substring(i, i + 4), 16));
                            i += 4;
                        }
                        default -> b.append(e);
                    }
                } else {
                    b.append(c);
                }
            }
            i++;
            return b.toString();
        }

        private void ws() {
            while (i < s.length() && Character.isWhitespace(s.charAt(i))) {
                i++;
            }
        }

        private void expect(char c) {
            if (i >= s.length() || s.charAt(i) != c) {
                throw new IllegalArgumentException("expected '" + c + "' at offset " + i + " of project.json");
            }
            i++;
        }
    }
}
