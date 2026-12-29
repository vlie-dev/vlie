//! source: 27
//! module-options: :lib --add-modules jdk.incubator.vector
//! tests: J04012 unread-jdk-class-named-by-class-path-signature
//! verdict: javac 27.0.1.1 reject h=6361f33e8926ef4d compiler.warn.incubating.modules@0:0 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@25:30
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
// Build module :lib adds the incubator module, so its signature names
// IntVector legally. :app's unnamed module reads that signature from the
// class path and doesn't read jdk.incubator.vector, so javac never finds
// IntVector and reports `cant.access` at the call, not an access error at
// the member.
package api;

public class Api {
    public static jdk.incubator.vector.IntVector vector() {
        return null;
    }
}
// ===== file: app/use/Use.java =====
// MODULE: :app -> :lib
package use;

class Use {
    int use() {
        return api.Api.vector().length();
        //~^ J04012 unread-jdk-class-named-by-class-path-signature
    }
}
