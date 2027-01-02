//! xlint: overrides
//! verdict: javac 27.0.1.1 reject h=725b586721b15d68 compiler.err.override.meth(compiler.misc.cant.override,-)@16:18 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@18:18 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@20:18 compiler.err.override.meth(compiler.misc.cant.override,-)@22:18 compiler.err.override.static(compiler.misc.cant.override,-)@24:25 compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@26:18 compiler.err.override.meth(compiler.misc.cant.override,-)@30:18 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@32:18 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@34:18 compiler.err.override.meth(compiler.misc.cant.override,-)@36:18 compiler.err.override.static(compiler.misc.cant.override,-)@38:25 compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@40:18
// Local and anonymous classes use the inherited signatures of their
// actual superclass, like an indexed source class.
class Base {
    final void closed() {}
    int result() { return 0; }
    public void visible() {}
    static void staticMethod() {}
    void instanceMethod() {}
    void variable(int... values) {}
}
class C {
    void m() {
        class Local extends Base {
            void closed() {}
//~^ J13007 body-class-final-method
            long result() { return 0; }
//~^ J13004 body-class-incompatible-return
            void visible() {}
//~^ J13005 body-class-weaker-access
            void staticMethod() {}
//~^ J13013 body-class-static-method
            static void instanceMethod() {}
//~^ J13029 body-class-instance-method
            void variable(int[] values) {}
//~^ J13017 body-class-varargs
        }
        Object a = new Base() {
            void closed() {}
//~^ J13007 body-class-final-method
            long result() { return 0; }
//~^ J13004 body-class-incompatible-return
            void visible() {}
//~^ J13005 body-class-weaker-access
            void staticMethod() {}
//~^ J13013 body-class-static-method
            static void instanceMethod() {}
//~^ J13029 body-class-instance-method
            void variable(int[] values) {}
//~^ J13017 body-class-varargs
        };
    }
}
