//! tests: K12002 java-source-module-null-marked
//! verdict: kotlinc 2.5.0 reject h=b1c66f99b8f36854 NULL_FOR_NONNULL_TYPE@60:15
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
// ===== file: module-info.java =====
@org.jspecify.annotations.NullMarked
module demo.marked {
    requires kotlin.stdlib;
    exports org.jspecify.annotations;
    exports pkg;
    exports optout;
}
// ===== file: pkg/ModuleDoc.java =====
package pkg;

public class ModuleDoc {
    public void title(String s) {}
    public String text() { return ""; }
}
// ===== file: pkg/ClassOptOut.java =====
package pkg;

import org.jspecify.annotations.NullUnmarked;

@NullUnmarked
public class ClassOptOut {
    public void title(String s) {}
}
// ===== file: optout/package-info.java =====
@org.jspecify.annotations.NullUnmarked
package optout;
// ===== file: optout/PackageOptOut.java =====
package optout;

public class PackageOptOut {
    public void title(String s) {}
}
// ===== file: usage.kt =====
import pkg.ModuleDoc
import pkg.ClassOptOut
import optout.PackageOptOut

fun checkModuleNullMarked(doc: ModuleDoc, classOptOut: ClassOptOut, pkgOptOut: PackageOptOut): Int {
    doc.title("ok")
    doc.title(null) //~ K12002
    val t: String = doc.text()
    classOptOut.title(null)
    pkgOptOut.title(null)
    return t.length
}
