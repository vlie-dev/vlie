//! verdict: javac 27.0.1.1 reject h=addba79a3fcd380b compiler.err.report.access@42:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@43:20 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@44:9 compiler.err.cant.resolve.args(-,kindname.constructor)@45:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@45:20 compiler.err.cant.apply.symbols(-,kindname.constructor)@47:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@48:9 compiler.err.report.access@49:9 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@50:9 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@51:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@57:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@58:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@59:9 compiler.err.cant.apply.diamond(compiler.misc.diamond,-)@60:9 compiler.err.cant.apply.diamond(compiler.misc.diamond,-)@61:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@71:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@72:9 compiler.err.report.access@79:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@85:15 compiler.err.cant.apply.symbols(-,kindname.constructor)@91:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@96:21 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@99:1
// ===== file: p/Guarded.java =====
package p;

public class Guarded {
    protected Guarded(int a) {}
    protected Guarded(String s) {}
}
// ===== file: Use.java =====
import p.Guarded;

class Hidden {
    private Hidden(int a) {}
}

class Several {
    private Several(int a) {}
    private Several(String s) {}
}

class Ambiguous {
    private Ambiguous(Integer a) {}
    private Ambiguous(String s) {}
}

class Twin<T> {
    private Twin(T value) {}
    private Twin(int value) {}
}

class Torn<T> {
    private Torn(Integer a) {}
    private Torn(String s) {}
}

class Bounded<T extends Number> {
    private Bounded(T value) {}
}

class Use {
    void create() {
        new Hidden(1); //~ J04001 hidden-constructor-applies
        new Hidden("x"); //~ J11003 hidden-constructor-argument
        new Hidden(); //~ J11001 hidden-constructor-arity
        new Hidden("x") {}; //~ J11003 hidden-constructor-argument
//~^ J11015 rejected-argument
        new Several(1); //~ J11002 hidden-constructor-overloads
        new Several(true); //~ J11002 hidden-constructor-overloads
        new Bounded<>(1); //~ J04001 hidden-constructor-applies
        new Bounded<>("x"); //~ J10001 hidden-constructor-diamond
        new Bounded<>(); //~ J10001 hidden-constructor-diamond
    }
}

class Several2 {
    void create() {
        new Several(1) {}; //~ J11002 hidden-constructor-overloads
        new Ambiguous(null); //~ J11002 hidden-constructor-overloads
        new Ambiguous(null) {}; //~ J11002 hidden-constructor-overloads
        new Twin<>(1); //~ J10001 hidden-constructor-diamond
        new Torn<>(null); //~ J10001 hidden-constructor-diamond
    }
}

class Sub extends Guarded {
    Sub() {
        super(1);
    }

    void create() {
        new Guarded(1); //~ J11002 hidden-constructor-overloads
        new Guarded(null); //~ J11002 hidden-constructor-overloads
        new Guarded(1) {};
    }
}

class SuperApplies extends Hidden {
    SuperApplies() {
        super(1); //~ J04001 hidden-constructor-applies
    }
}

class SuperWrongType extends Hidden {
    SuperWrongType() {
        super("x"); //~ J11003 hidden-constructor-argument
    }
}

class SuperOverloads extends Several {
    SuperOverloads() {
        super(true); //~ J11002 hidden-constructor-overloads
    }
}

class ImplicitSuper extends Hidden {
    ImplicitSuper() {} //~ J11001 hidden-constructor-arity
}

class DefaultSuper extends Hidden {} //~ J11001 hidden-constructor-arity
