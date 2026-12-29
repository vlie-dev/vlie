//! kotlin-module-name: example
//! verdict: javac 27.0.1.1 reject h=6db5b4b08eaa4d0f compiler.err.method.does.not.override.superclass@12:5
// ===== file: example/Action.kt =====
package example
interface Action {
    fun apply(value: String)
}
// ===== file: example/Action$Impl.java =====
package example;
public final class Action$Impl implements Action {
    @Override public void apply(String value) {}
    @Override public void apply(int value) {}
//  ^ J13012 top-level-dollar-kotlin-interface
}
