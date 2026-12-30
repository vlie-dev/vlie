//! varies: combined with enum constructor and final interface checks
//! verdict: javac 27.0.1.1 reject h=2da645246f914495 compiler.err.mod.not.allowed.here@5:12 compiler.err.mod.not.allowed.here@9:20 compiler.err.illegal.combination.of.modifiers@12:7
enum E {
    A;
    public E() {}
//  ^^^^^^ J02010 public-enum-constructor
}
interface I {
    protected void m();
//  ^^^^^^^^^ J02010 protected-interface-method
}
final interface J {}
//~^ J02009 final-interface
