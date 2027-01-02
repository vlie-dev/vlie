//! xlint: exports
// ===== file: m/p/Types.kt =====
package p

private class Hidden

internal class Shared
// ===== file: m/q/Notes.kt =====
package q

@MustBeDocumented
annotation class Shown

annotation class Bare
// ===== file: m/module-info.java =====
module m { exports p; }
// ===== file: m/p/C.java =====
package p;

// A client reads the class files: `internal` is `public` there, and
// `@MustBeDocumented` is `@Documented`.
@q.Bare
@q.Shown
//~^ J25021 kotlin-documented-annotation
public class C {
    public Hidden hidden;
    //~^ J25020 kotlin-private-class
    public Shared shared;
}
