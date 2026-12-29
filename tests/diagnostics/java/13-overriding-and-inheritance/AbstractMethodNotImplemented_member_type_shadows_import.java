//! tests: J13008 member-type-shadows-import
//! verdict: javac 27.0.1.1 reject h=b3ebb2657931e5aa compiler.err.does.not.override.abstract@12:19
// ===== file: p/Task.java =====
package p;
public interface Task { void run(); }
// ===== file: q/Outer.java =====
package q;
import p.Task;
public class Outer {
    public interface Task {}
    public static class Impl implements Task {}
    public static class Direct implements p.Task {}
//  ^^^^^^^^^^^^^^^^^^^^^^^^^^ J13008 interface-method
}
