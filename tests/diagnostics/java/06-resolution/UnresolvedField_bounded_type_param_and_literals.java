//! verdict: javac 27.0.1.1 reject h=b2f6d0fe952df60f compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@22:18 compiler.err.cant.deref@26:20 compiler.err.array.req.but.found@27:18 compiler.err.report.access@31:23 compiler.err.not.encl.class@35:18 compiler.err.illegal.static.intf.meth.call@39:12
class Foo {
    int present;
}

class Holder {
    private static class Hidden {
        static int V = 1;
    }
}

interface BaseIface {
    default void f() {}
}

interface StaticIface {
    static void m() {}
}

class BoundedTypeParamAndLiterals implements BaseIface {
    <T extends Foo> void missingField(T t) {
        int x = t.missing; //~ J06006
    }

    void primitiveLiterals() {
        int a = (1).foo; //~ J08003
        int b = 1[0]; //~ J08004
    }

    void siblingPrivateNested() {
        int x = Holder.Hidden.V; //~ J04004
    }

    static void interfaceSuperInStatic() {
        BaseIface.super.f(); //~ J07003
    }

    void staticInterfaceMethodThroughInstance(StaticIface s) {
        s.m(); //~ J07017
    }
}
