// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.lang.model.element.Element;
import javax.lang.model.element.TypeElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.ExecutableType;
import javax.lang.model.type.IntersectionType;
import javax.lang.model.type.TypeKind;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.UnionType;
import javax.lang.model.type.WildcardType;

import com.sun.source.tree.AssignmentTree;
import com.sun.source.tree.CompilationUnitTree;
import com.sun.source.tree.DirectiveTree;
import com.sun.source.tree.ExpressionTree;
import com.sun.source.tree.LambdaExpressionTree;
import com.sun.source.tree.ModuleTree;
import com.sun.source.tree.ReturnTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.JavacTask;
import com.sun.source.util.SourcePositions;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import com.sun.source.util.TreeScanner;
import com.sun.source.util.Trees;
import com.sun.tools.javac.api.BasicJavacTask;
import com.sun.tools.javac.code.Symbol;
import com.sun.tools.javac.code.Symtab;
import com.sun.tools.javac.code.Type;
import com.sun.tools.javac.code.Types;
import com.sun.tools.javac.tree.JCTree;
import com.sun.tools.javac.tree.TreeInfo;

/** Emits types from the attributed javac tree, before desugaring or code generation. */
final class JavacTypes {
    private static final String PREFIX = "VLIE_TYPE\t";
    private static final String UNKNOWN = "unknown";
    private static final String NOT_NULL = "not_null";
    private static final String NULLABLE = "nullable";

    private JavacTypes() {}

    /** The diagnostics run is independent, so attribution for comparison cannot change its verdict. */
    static void extract(JavacTask task, boolean annotationProcessing) throws IOException {
        Set<CompilationUnitTree> units = new LinkedHashSet<>();
        task.parse().forEach(units::add);
        // Processors such as Lombok create attributed nodes with positions
        // borrowed from source annotations and fields. They have no written
        // counterpart. Track the parsed node identities before processors
        // run; still traverse new wrappers to reach original descendants.
        Set<Tree> written = annotationProcessing
            ? Collections.newSetFromMap(new IdentityHashMap<>()) : null;
        if (written != null) {
            TreeScanner<Void, Void> collector = new TreeScanner<>() {
                @Override public Void scan(Tree tree, Void ignored) {
                    if (tree != null) written.add(tree);
                    return super.scan(tree, ignored);
                }
            };
            for (CompilationUnitTree unit : units) collector.scan(unit, null);
        }
        Trees trees = Trees.instance(task);
        try {
            for (Element element : task.analyze()) {
                TreePath path = trees.getPath(element);
                if (path != null) units.add(path.getCompilationUnit());
            }
        } catch (RuntimeException | AssertionError failure) {
            // Some rejected syntax trees abort attribution in javac itself.
            // Its parsed trees still contain any types established before that
            // failure. Record only those and retain the actual compiler cause.
            partial("javac analysis", failure);
        }
        var context = ((BasicJavacTask) task).getContext();
        Types types = Types.instance(context);
        Symtab symbols = Symtab.instance(context);
        for (CompilationUnitTree unit : units) {
            if (unit.getSourceFile() == null) continue;
            try {
                new Scanner(unit, trees, types, symbols, written).scan(unit, null);
            } catch (RuntimeException | AssertionError failure) {
                partial("javac attributed-tree scan", failure);
            }
        }
    }

    private static void partial(String phase, Throwable failure) {
        Throwable cause = failure;
        while (cause.getCause() != null && cause.getCause() != cause) cause = cause.getCause();
        String location = cause.getStackTrace().length == 0 ? "" : " at " + cause.getStackTrace()[0];
        String message = (phase + ": " + cause + location).replace('\n', ' ').replace('\r', ' ').replace('\t', ' ');
        System.out.println("VLIE_TYPES_PARTIAL\t" + message);
    }

    private static final class Scanner extends TreePathScanner<Void, Void> {
        private final CompilationUnitTree unit;
        private final SourcePositions positions;
        private final Types types;
        private final Symtab symbols;
        private final Set<Tree> written;
        private final String path;
        private final CharSequence source;
        private final List<Integer> lineStarts = new ArrayList<>();
        private final Set<String> rows = new LinkedHashSet<>();

        Scanner(CompilationUnitTree unit, Trees trees, Types types, Symtab symbols, Set<Tree> written) throws IOException {
            this.unit = unit;
            this.positions = trees.getSourcePositions();
            this.types = types;
            this.symbols = symbols;
            this.written = written;
            this.path = new File(unit.getSourceFile().toUri()).getAbsolutePath();
            this.source = unit.getSourceFile().getCharContent(true);
            lineStarts.add(0);
            for (int i = 0; i < source.length(); i++) {
                char ch = source.charAt(i);
                if (ch == '\r' && i + 1 < source.length() && source.charAt(i + 1) == '\n') i++;
                if (ch == '\r' || ch == '\n') lineStarts.add(i + 1);
            }
        }

        @Override
        public Void scan(Tree tree, Void ignored) {
            if (tree instanceof JCTree jc && (written == null || written.contains(tree))) {
                long start = positions.getStartPosition(unit, tree);
                long end = positions.getEndPosition(unit, tree);
                if (start >= 0 && end > start && end <= source.length()) {
                    if (tree instanceof ExpressionTree && isValueExpression(jc)) {
                        emit(start, end, "expression", type(jc.type));
                        TypeMirror expected = expectedType(jc);
                        if (usable(expected)) emit(start, end, "expected", type(expected));
                    }
                    if (jc instanceof JCTree.JCVariableDecl variable
                        && variable.isImplicitlyTyped() && variable.sym != null) {
                        long nameStart = variable.pos;
                        long nameEnd = nameStart + variable.name.length();
                        if (nameStart >= start && nameEnd > nameStart && nameEnd <= end
                            && source.subSequence((int) nameStart, (int) nameEnd).toString()
                                .contentEquals(variable.name)) {
                            emit(nameStart, nameEnd, "declaration", type(variable.sym.type));
                        } else {
                            // Unicode escapes change the spelling's length. Retain the declaration's
                            // own range instead of guessing its token width.
                            emit(start, end, "declaration", type(variable.sym.type));
                        }
                    }
                    if (jc instanceof JCTree.JCMethodInvocation call) {
                        recordCall(start, end, TreeInfo.symbol(call.meth), call.meth.type, call.typeargs, null);
                    } else if (jc instanceof JCTree.JCNewClass call) {
                        recordCall(start, end, call.constructor, call.constructorType, call.typeargs, call.clazz.type);
                    } else if (jc instanceof JCTree.JCMemberReference reference) {
                        recordCall(start, end, reference.sym, reference.referentType, reference.typeargs, null);
                    } else if (jc instanceof JCTree.JCLambda lambda && usable(lambda.target)) {
                        try {
                            emit(start, end, "signature", type(types.findDescriptorType(lambda.target)));
                        } catch (Types.FunctionDescriptorLookupError invalidTarget) {
                            // An erroneous functional target has no selected descriptor.
                        }
                    }
                }
            }
            return super.scan(tree, ignored);
        }

        private boolean isValueExpression(JCTree expression) {
            if (!usable(expression.type) || expression.type.getKind() == TypeKind.EXECUTABLE
                || inTypeSyntax(expression)) return false;
            // javac represents an annotation's member/value pair as a
            // JCAssign. The written pair is annotation syntax, not a value
            // expression; the member's actual value is visited separately.
            if (expression instanceof JCTree.JCAssign && getCurrentPath() != null
                && getCurrentPath().getLeaf() instanceof JCTree.JCAnnotation) return false;
            if (expression instanceof JCTree.JCPrimitiveTypeTree
                || expression instanceof JCTree.JCArrayTypeTree
                || expression instanceof JCTree.JCTypeApply
                || expression instanceof JCTree.JCTypeIntersection
                || expression instanceof JCTree.JCTypeUnion
                || expression instanceof JCTree.JCWildcard
                || expression instanceof JCTree.JCAnnotatedType
                || expression instanceof JCTree.JCAnnotation) return false;
            if (expression instanceof JCTree.JCIdent || expression instanceof JCTree.JCFieldAccess) {
                Symbol symbol = TreeInfo.symbol(expression);
                if ((symbol instanceof Symbol.TypeSymbol || symbol instanceof Symbol.PackageSymbol
                    || symbol instanceof Symbol.MethodSymbol) && expression.type.getKind() != TypeKind.ERROR) return false;
            }
            return true;
        }

        private boolean inTypeSyntax(JCTree expression) {
            Tree child = expression;
            for (TreePath cursor = getCurrentPath(); cursor != null; cursor = cursor.getParentPath()) {
                Tree parent = cursor.getLeaf();
                // The compiler inserts a concrete type tree at the written `var` range.
                // It is a declaration type, not an expression at that source position.
                if (parent instanceof JCTree.JCVariableDecl variable && variable.vartype == child
                    || parent instanceof JCTree.JCMethodDecl method && (method.restype == child || method.thrown.contains(child))
                    || parent instanceof JCTree.JCClassDecl cls && (cls.extending == child || cls.implementing.contains(child) || cls.permitting.contains(child))
                    || parent instanceof JCTree.JCTypeCast cast && cast.clazz == child
                    || parent instanceof JCTree.JCNewClass call && (call.clazz == child || call.typeargs.contains(child))
                    || parent instanceof JCTree.JCMethodInvocation call && call.typeargs.contains(child)
                    || parent instanceof JCTree.JCNewArray array && array.elemtype == child
                    || parent instanceof JCTree.JCInstanceOf test && test.pattern == child
                    || parent instanceof JCTree.JCTypeApply || parent instanceof JCTree.JCTypeParameter
                    || parent instanceof JCTree.JCWildcard || parent instanceof JCTree.JCImport
                    || parent instanceof JCTree.JCPackageDecl
                    || parent instanceof ModuleTree module && module.getName() == child
                    || parent instanceof DirectiveTree) return true;
                if (!(parent instanceof ExpressionTree)) return false;
                child = parent;
            }
            return false;
        }

        /** Expected types available from the attributed parent, rather than a re-attribution. */
        private TypeMirror expectedType(JCTree expression) {
            TreePath parentPath = getCurrentPath();
            if (parentPath == null) return null;
            Tree parent = parentPath.getLeaf();
            // These fixed targets are the types javac Attr supplies when it
            // attributes a condition, guard, array index, or dimension.
            if (parent instanceof JCTree.JCIf branch && branch.cond == expression
                || parent instanceof JCTree.JCWhileLoop loop && loop.cond == expression
                || parent instanceof JCTree.JCDoWhileLoop loop && loop.cond == expression
                || parent instanceof JCTree.JCForLoop loop && loop.cond == expression
                || parent instanceof JCTree.JCConditional conditional && conditional.cond == expression
                || parent instanceof JCTree.JCAssert assertion && assertion.cond == expression
                || parent instanceof JCTree.JCCase arm && arm.guard == expression) return symbols.booleanType;
            if (parent instanceof JCTree.JCArrayAccess access && access.index == expression
                || parent instanceof JCTree.JCNewArray array && array.dims.contains(expression)) return symbols.intType;
            // Attr first attributes a throw operand without a target and then
            // checks its compatibility with Throwable. Expected records both
            // attribution contexts and the compiler's compatibility targets.
            if (parent instanceof JCTree.JCThrow thrown && thrown.expr == expression) return symbols.throwableType;
            if (parent instanceof VariableTree variable && variable.getInitializer() == expression
                && parent instanceof JCTree.JCVariableDecl decl && !decl.isImplicitlyTyped()
                && decl.sym != null) return decl.sym.type;
            if (parent instanceof AssignmentTree assignment && assignment.getExpression() == expression
                && assignment.getVariable() instanceof JCTree lhs) {
                if (lhs.type instanceof ExecutableType member) {
                    TreePath container = parentPath.getParentPath();
                    // The annotation-member symbol is a zero-argument method.
                    // Its return type, not the executable signature, is the
                    // target of the annotation value (JLS 9.7.1).
                    if (container != null && container.getLeaf() instanceof JCTree.JCAnnotation)
                        return annotationValueType(member.getReturnType(), expression);
                    return null;
                }
                return lhs.type;
            }
            if (parent instanceof JCTree.JCMethodDecl method && method.defaultValue == expression
                && method.sym != null) return annotationValueType(method.sym.getReturnType(), expression);
            if (parent instanceof ReturnTree returned && returned.getExpression() == expression) {
                for (TreePath cursor = parentPath.getParentPath(); cursor != null; cursor = cursor.getParentPath()) {
                    if (cursor.getLeaf() instanceof JCTree.JCMethodDecl method && method.sym != null)
                        return method.sym.getReturnType();
                    if (cursor.getLeaf() instanceof JCTree.JCLambda lambda) return lambdaResult(lambda);
                }
            }
            if (parent instanceof LambdaExpressionTree lambda && lambda.getBody() == expression
                && parent instanceof JCTree.JCLambda typed) return lambdaResult(typed);
            if (parent instanceof JCTree.JCMethodInvocation call)
                return formalType(call.args, expression, call.meth.type, call.varargsElement);
            if (parent instanceof JCTree.JCNewClass call)
                return formalType(call.args, expression, call.constructorType, call.varargsElement);
            if (parent instanceof JCTree.JCNewArray array && array.elems != null && array.elems.contains(expression)
                && array.type instanceof ArrayType type) return type.getComponentType();
            if (parent instanceof JCTree.JCConditional conditional
                && (conditional.truepart == expression || conditional.falsepart == expression)
                && conditional.isPoly()) return conditional.type;
            if (parent instanceof JCTree.JCYield yield && yield.value == expression
                && yield.target instanceof JCTree.JCSwitchExpression target && target.isPoly()) return target.type;
            if (parent instanceof JCTree.JCCase arm && arm.body == expression) {
                for (TreePath cursor = parentPath.getParentPath(); cursor != null; cursor = cursor.getParentPath()) {
                    if (cursor.getLeaf() instanceof JCTree.JCSwitchExpression target)
                        return target.isPoly() ? target.type : null;
                    if (cursor.getLeaf() instanceof JCTree.JCSwitch) return null;
                }
            }
            return null;
        }

        private TypeMirror annotationValueType(TypeMirror declared, JCTree expression) {
            // An array-valued annotation member permits a single element in
            // place of an array initializer; that element has the component
            // type as its expected type.
            if (declared instanceof ArrayType array && !(expression instanceof JCTree.JCNewArray))
                return array.getComponentType();
            return declared;
        }

        private TypeMirror lambdaResult(JCTree.JCLambda lambda) {
            if (!usable(lambda.target)) return null;
            try {
                return types.findDescriptorType(lambda.target).getReturnType();
            } catch (Types.FunctionDescriptorLookupError invalidTarget) {
                return null;
            }
        }

        private TypeMirror formalType(List<? extends JCTree> args, JCTree expression, Type signature, Type varargsElement) {
            if (!(signature instanceof ExecutableType method)) return null;
            int argument = args.indexOf(expression);
            if (argument < 0) return null;
            List<? extends TypeMirror> parameters = method.getParameterTypes();
            if (varargsElement != null && argument >= parameters.size() - 1) return varargsElement;
            return argument < parameters.size() ? parameters.get(argument) : null;
        }

        /** Records the already-selected callable and recovers its actual generic instantiation from its signature. */
        private void recordCall(long start, long end, Symbol symbol, Type signature,
                                List<? extends JCTree> explicit, Type constructed) {
            if (!(signature instanceof ExecutableType method)) return;
            emit(start, end, "signature", type(signature));
            List<TypeMirror> arguments = new ArrayList<>();
            if (constructed instanceof DeclaredType declared) arguments.addAll(declared.getTypeArguments());
            if (symbol != null && symbol.type instanceof Type.ForAll generic) {
                Map<Element, TypeMirror> solutions = new IdentityHashMap<>();
                // Compare declared and instantiated signatures, without guessing from the
                // argument expressions' conversions or from printed compiler messages.
                match(generic.getParameterTypes(), method.getParameterTypes(), solutions);
                match(generic.getReturnType(), method.getReturnType(), solutions);
                match(generic.getThrownTypes(), method.getThrownTypes(), solutions);
                for (int i = 0; i < generic.tvars.size(); i++) {
                    TypeVariable variable = (TypeVariable) generic.tvars.get(i);
                    TypeMirror actual = explicit != null && i < explicit.size()
                        ? explicit.get(i).type : solutions.get(variable.asElement());
                    // A variable absent from the instantiated signature has no surviving
                    // attributed occurrence. Preserve it as a variable instead of guessing.
                    arguments.add(actual == null ? variable : actual);
                }
            }
            if (!arguments.isEmpty()) emit(start, end, "type_arguments", tuple(arguments));
        }

        private void match(List<? extends TypeMirror> formals, List<? extends TypeMirror> actuals,
                           Map<Element, TypeMirror> solutions) {
            for (int i = 0; i < Math.min(formals.size(), actuals.size()); i++)
                match(formals.get(i), actuals.get(i), solutions);
        }

        private void match(TypeMirror formal, TypeMirror actual, Map<Element, TypeMirror> solutions) {
            if (formal == null || actual == null || actual.getKind() == TypeKind.ERROR) return;
            if (formal instanceof TypeVariable variable) solutions.putIfAbsent(variable.asElement(), actual);
            else if (formal instanceof ArrayType left && actual instanceof ArrayType right)
                match(left.getComponentType(), right.getComponentType(), solutions);
            else if (formal instanceof DeclaredType left && actual instanceof Type right
                && left.asElement() instanceof Symbol owner) {
                Type projected = types.asSuper(right, owner);
                if (projected instanceof DeclaredType declared)
                    match(left.getTypeArguments(), declared.getTypeArguments(), solutions);
            } else if (formal instanceof WildcardType left && actual instanceof WildcardType right) {
                match(left.getExtendsBound(), right.getExtendsBound(), solutions);
                match(left.getSuperBound(), right.getSuperBound(), solutions);
            }
        }

        private String position(long offset) {
            int line = Collections.binarySearch(lineStarts, (int) offset);
            if (line < 0) line = -line - 2;
            return "{\"line\":" + (line + 1) + ",\"column\":" + (offset - lineStarts.get(line) + 1) + "}";
        }

        private void emit(long start, long end, String role, String value) {
            if (start < 0 || end <= start || end > source.length()) return;
            String row = PREFIX + "{\"path\":" + quote(path) + ",\"start\":" + start
                + ",\"end\":" + end + ",\"start_position\":" + position(start) + ",\"end_position\":" + position(end)
                + ",\"role\":" + quote(role) + ",\"type\":" + value + "}";
            if (rows.add(row)) System.out.println(row);
        }
    }

    private static boolean usable(TypeMirror type) {
        return type != null && type.getKind() != TypeKind.NONE
            && type.getKind() != TypeKind.PACKAGE && type.getKind() != TypeKind.MODULE;
    }

    private static String type(TypeMirror type) {
        return type(type, Collections.newSetFromMap(new IdentityHashMap<>()));
    }

    private static String type(TypeMirror mirror, Set<TypeMirror> visiting) {
        if (mirror == null) return node("error", UNKNOWN, "");
        if (!visiting.add(mirror)) {
            if (mirror instanceof Type.CapturedType) return node("capture_ref", UNKNOWN, "");
            if (mirror instanceof TypeVariable variable)
                return namedVariable(variable.asElement().getSimpleName().toString());
            return node("error", UNKNOWN, "");
        }
        String result = switch (mirror.getKind()) {
            case BOOLEAN, BYTE, SHORT, INT, LONG, CHAR, FLOAT, DOUBLE ->
                node("primitive", NOT_NULL, ",\"name\":" + quote(mirror.getKind().name().toLowerCase(java.util.Locale.ROOT)));
            case VOID -> node("void", NOT_NULL, "");
            case NULL -> node("bottom", NULLABLE, "");
            case ERROR -> node("error", UNKNOWN, "");
            case ARRAY -> node("array", UNKNOWN, ",\"element\":" + type(((ArrayType) mirror).getComponentType(), visiting));
            case INTERSECTION -> node("intersection", UNKNOWN, ",\"types\":" + list(((IntersectionType) mirror).getBounds(), visiting));
            case UNION -> node("union", UNKNOWN, ",\"types\":" + list(((UnionType) mirror).getAlternatives(), visiting));
            case TYPEVAR -> {
                TypeVariable variable = (TypeVariable) mirror;
                if (mirror instanceof Type.CapturedType) {
                    TypeMirror lowerBound = variable.getLowerBound();
                    String lower = !usable(lowerBound) || lowerBound.getKind() == TypeKind.NULL ? ""
                        : ",\"lower\":" + type(lowerBound, visiting);
                    yield node("captured", UNKNOWN, lower + ",\"upper\":" + type(variable.getUpperBound(), visiting));
                }
                yield namedVariable(variable.asElement().getSimpleName().toString());
            }
            case DECLARED -> {
                DeclaredType declared = (DeclaredType) mirror;
                TypeElement element = (TypeElement) declared.asElement();
                if (element.getNestingKind() == javax.lang.model.element.NestingKind.ANONYMOUS) {
                    List<TypeMirror> parents = new ArrayList<>();
                    if (usable(element.getSuperclass())) parents.add(element.getSuperclass());
                    parents.addAll(element.getInterfaces());
                    yield node("anonymous", UNKNOWN, ",\"types\":" + list(parents, visiting));
                }
                String name = element.getQualifiedName().toString();
                if (name.isEmpty()) name = element.getSimpleName().toString();
                List<String> arguments = new ArrayList<>();
                for (TypeMirror argument : declared.getTypeArguments()) arguments.add(argument(argument, visiting));
                String outer = usable(declared.getEnclosingType())
                    ? ",\"outer\":" + type(declared.getEnclosingType(), visiting) : "";
                yield node("nominal", UNKNOWN, ",\"name\":" + quote(name) + ",\"arguments\":[" + String.join(",", arguments) + "]" + outer);
            }
            case EXECUTABLE -> {
                ExecutableType method = (ExecutableType) mirror;
                yield node("function", UNKNOWN, ",\"parameters\":" + list(method.getParameterTypes(), visiting)
                    + ",\"result\":" + type(method.getReturnType(), visiting) + ",\"suspend\":false");
            }
            case WILDCARD -> {
                WildcardType wildcard = (WildcardType) mirror;
                String lower = wildcard.getSuperBound() == null ? "" : ",\"lower\":" + type(wildcard.getSuperBound(), visiting);
                String upper = wildcard.getExtendsBound() == null
                    ? node("nominal", UNKNOWN, ",\"name\":\"java.lang.Object\",\"arguments\":[]")
                    : type(wildcard.getExtendsBound(), visiting);
                yield node("captured", UNKNOWN, lower + ",\"upper\":" + upper);
            }
            default -> node("error", UNKNOWN, "");
        };
        visiting.remove(mirror);
        return result;
    }

    private static String namedVariable(String name) {
        return node("type_parameter", UNKNOWN, ",\"name\":" + quote(name));
    }

    private static String argument(TypeMirror value, Set<TypeMirror> visiting) {
        if (value instanceof WildcardType wildcard) {
            if (wildcard.getExtendsBound() != null)
                return "{\"variance\":\"out\",\"type\":" + type(wildcard.getExtendsBound(), visiting) + "}";
            if (wildcard.getSuperBound() != null)
                return "{\"variance\":\"in\",\"type\":" + type(wildcard.getSuperBound(), visiting) + "}";
            return "{\"variance\":\"star\"}";
        }
        return "{\"variance\":\"invariant\",\"type\":" + type(value, visiting) + "}";
    }

    private static String tuple(List<? extends TypeMirror> values) {
        return node("tuple", UNKNOWN, ",\"types\":" + list(values, Collections.newSetFromMap(new IdentityHashMap<>())));
    }

    private static String list(List<? extends TypeMirror> values, Set<TypeMirror> visiting) {
        List<String> output = new ArrayList<>();
        for (TypeMirror value : values) output.add(type(value, visiting));
        return "[" + String.join(",", output) + "]";
    }

    private static String node(String kind, String nullability, String fields) {
        return "{\"kind\":" + quote(kind) + ",\"nullability\":" + quote(nullability) + fields + "}";
    }

    private static String quote(String value) {
        StringBuilder json = new StringBuilder("\"");
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            if (ch == '\\' || ch == '"') json.append('\\').append(ch);
            else if (ch < 32) json.append(String.format("\\u%04x", (int) ch));
            else json.append(ch);
        }
        return json.append('"').toString();
    }
}
