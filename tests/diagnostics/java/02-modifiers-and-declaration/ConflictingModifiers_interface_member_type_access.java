//! tests: J02009 interface-member-type-access
//! tests: J02010 protected-interface-method
//! verdict: javac 27.0.1.1 reject h=59e8ca0c94f70f03 compiler.err.illegal.combination.of.modifiers@5:13 compiler.err.illegal.combination.of.modifiers@8:15 compiler.err.mod.not.allowed.here@11:20
interface Api {
    private class Hidden {}
//~^ J02009 interface-member-type-access

    protected interface Nested {}
//~^ J02009 interface-member-type-access

    protected void run();
//~^ J02010 protected-interface-method
}
