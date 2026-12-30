//! tests: K12002 java-bytecode-package-null-marked
//! verdict: kotlinc 2.4.20 reject h=77a70c24a9bf0f22 NULL_FOR_NONNULL_TYPE@99:15 ARGUMENT_TYPE_MISMATCH@100:15 NULL_FOR_NONNULL_TYPE@102:26 ARGUMENT_TYPE_MISMATCH@103:26 NULL_FOR_NONNULL_TYPE@105:14 ARGUMENT_TYPE_MISMATCH@106:14 NULL_FOR_NONNULL_TYPE@107:18 INITIALIZER_TYPE_MISMATCH@111:19
//! options: -Xjspecify-annotations=strict
// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}
// ===== file: classpath/lib/org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}
// ===== file: classpath/lib/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}
// ===== file: classpath/lib/org/demo/package-info.java =====
@org.jspecify.annotations.NullMarked
package org.demo;
// ===== file: classpath/lib/org/demo/Document.java =====
package org.demo;

import org.jspecify.annotations.Nullable;

public class Document {
    public Document(String label) {}
    public void title(String s) {}
    public <T> T identity(T x) { return x; }
    public String text() { return ""; }
    public @Nullable String maybe() { return null; }
    public String[][] grid() { return new String[0][0]; }
}
// ===== file: classpath/lib/org/demo/OptOut.java =====
package org.demo;

import org.jspecify.annotations.NullUnmarked;

@NullUnmarked
public class OptOut {
    public void title(String s) {}
}
// ===== file: classpath/lib/org/plain/Plain.java =====
package org.plain;

public class Plain {
    public void title(String s) {}
}
// ===== file: classpath/lib/org/plain/Outer.java =====
package org.plain;

import org.jspecify.annotations.NullMarked;
import org.jspecify.annotations.NullUnmarked;

@NullMarked
public class Outer {
    public static class InheritedInner {
        public void accept(String s) {}
    }

    @NullUnmarked
    public static class UnmarkedInner {
        public void accept(String s) {}
    }
}
// ===== file: classpath/lib/org/plain/Outer$Helper.java =====
package org.plain;

public class Outer$Helper {
    public void accept(String s) {}
}
// ===== file: usage.kt =====
import org.demo.Document
import org.demo.OptOut
import org.plain.Outer
import org.plain.`Outer$Helper`
import org.plain.Plain

fun checkBytecodePackageNullMarked(
    doc: Document,
    optOut: OptOut,
    plain: Plain,
    inner: Outer.InheritedInner,
    unmarkedInner: Outer.UnmarkedInner,
    dollarTopLevel: `Outer$Helper`,
    nullableStr: String?,
): Int {
    doc.title("ok")
    doc.title(null) //~ K12002
    doc.title(nullableStr) //~ K12001
    doc.identity<String>("ok")
    doc.identity<String>(null) //~ K12002
    doc.identity<String>(nullableStr) //~ K12001
    Document("ok")
    Document(null) //~ K12002
    Document(nullableStr) //~ K12001
    inner.accept(null) //~ K12002
    unmarkedInner.accept(null)
    dollarTopLevel.accept(null)
    val t: String = doc.text()
    val m: String = doc.maybe() //~ K12001
    val g: Array<Array<String>> = doc.grid()
    optOut.title(null)
    plain.title(null)
    return t.length + m.length + g.size
}
