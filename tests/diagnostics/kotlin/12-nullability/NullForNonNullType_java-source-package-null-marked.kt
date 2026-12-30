//! tests: K12002 java-source-package-null-marked
//! verdict: kotlinc 2.4.20 reject h=98f49028afb01cfe NULL_FOR_NONNULL_TYPE@84:18 ARGUMENT_TYPE_MISMATCH@85:18 NULL_FOR_NONNULL_TYPE@87:29 ARGUMENT_TYPE_MISMATCH@88:29 NULL_FOR_NONNULL_TYPE@90:15 ARGUMENT_TYPE_MISMATCH@91:15 NULL_FOR_NONNULL_TYPE@92:19 INITIALIZER_TYPE_MISMATCH@95:19
//! options: -Xjspecify-annotations=strict
// ===== file: org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}
// ===== file: org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}
// ===== file: pkg/package-info.java =====
@org.jspecify.annotations.NullMarked
package pkg;
// ===== file: pkg/MarkedDoc.java =====
package pkg;

import org.jspecify.annotations.Nullable;
import org.jspecify.annotations.NullUnmarked;

public class MarkedDoc {
    public MarkedDoc(String label) {}
    public void title(String s) {}
    public <T> T identity(T x) { return x; }
    public String text() { return ""; }
    public @Nullable String maybe() { return null; }
    public String[][] grid() { return new String[0][0]; }

    public static class Nested {
        public void accept(String s) {}
    }

    @NullUnmarked
    public static class NestedOptOut {
        public void accept(String s) {}
    }
}
// ===== file: pkg/UnmarkedDoc.java =====
package pkg;

import org.jspecify.annotations.NullUnmarked;

@NullUnmarked
public class UnmarkedDoc {
    public void title(String s) {}
    public String text() { return ""; }
}
// ===== file: plain/PlainDoc.java =====
package plain;

public class PlainDoc {
    public void title(String s) {}
}
// ===== file: usage.kt =====
import pkg.MarkedDoc
import pkg.UnmarkedDoc
import plain.PlainDoc

fun checkPackageNullMarked(
    marked: MarkedDoc,
    nested: MarkedDoc.Nested,
    nestedOptOut: MarkedDoc.NestedOptOut,
    unmarked: UnmarkedDoc,
    plain: PlainDoc,
    nullableStr: String?,
): Int {
    marked.title("ok")
    marked.title(null) //~ K12002
    marked.title(nullableStr) //~ K12001
    marked.identity<String>("ok")
    marked.identity<String>(null) //~ K12002
    marked.identity<String>(nullableStr) //~ K12001
    MarkedDoc("ok")
    MarkedDoc(null) //~ K12002
    MarkedDoc(nullableStr) //~ K12001
    nested.accept(null) //~ K12002
    nestedOptOut.accept(null)
    val t: String = marked.text()
    val m: String = marked.maybe() //~ K12001
    val g: Array<Array<String>> = marked.grid()
    unmarked.title(null)
    plain.title(null)
    return t.length + m.length + g.size
}
