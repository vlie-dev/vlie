//! tests: K12002 java-bytecode-module-null-marked
//! verdict: kotlinc 2.4.20 reject h=08d806e8655df15f NULL_FOR_NONNULL_TYPE@59:15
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
// ===== file: classpath/lib/module-info.java =====
@org.jspecify.annotations.NullMarked
module demo.marked {
    exports org.jspecify.annotations;
    exports pkg;
    exports optout;
}
// ===== file: classpath/lib/pkg/ModuleDoc.java =====
package pkg;

public class ModuleDoc {
    public void title(String s) {}
    public String text() { return ""; }
}
// ===== file: classpath/lib/pkg/ClassOptOut.java =====
package pkg;

import org.jspecify.annotations.NullUnmarked;

@NullUnmarked
public class ClassOptOut {
    public void title(String s) {}
}
// ===== file: classpath/lib/optout/package-info.java =====
@org.jspecify.annotations.NullUnmarked
package optout;
// ===== file: classpath/lib/optout/PackageOptOut.java =====
package optout;

public class PackageOptOut {
    public void title(String s) {}
}
// ===== file: usage.kt =====
import pkg.ModuleDoc
import pkg.ClassOptOut
import optout.PackageOptOut

fun checkBytecodeModuleNullMarked(doc: ModuleDoc, classOptOut: ClassOptOut, pkgOptOut: PackageOptOut): Int {
    doc.title("ok")
    doc.title(null) //~ K12002
    val t: String = doc.text()
    classOptOut.title(null)
    pkgOptOut.title(null)
    return t.length
}
