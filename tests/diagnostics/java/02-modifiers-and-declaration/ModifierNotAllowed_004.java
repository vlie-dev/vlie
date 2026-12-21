//! verdict: javac 25.0.5 reject h=2da645246f914495 compiler.err.mod.not.allowed.here@4:12 compiler.err.mod.not.allowed.here@8:20 compiler.err.illegal.combination.of.modifiers@11:7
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
