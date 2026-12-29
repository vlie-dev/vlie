//! preview: true
//! verdict: javac 27.0.1.1 reject h=4e4c020a96bf9f79 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@37:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@42:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@47:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@53:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@58:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@63:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@70:33
class PrimitiveCastability {
    record Box(String s) {}

    boolean strToInt(String s) {
        return s instanceof int;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean intToStr(int i) {
        return i instanceof String;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean intToBool(int i) {
        return i instanceof boolean;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean integerToByte(Integer wi) {
        return wi instanceof byte;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean nullToInt() {
        return null instanceof int;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean arrayToInt(int[] a) {
        return a instanceof int;
//~^ J08007 primitive-pattern-inconvertible
    }

    boolean intToArray(int i) {
        return i instanceof int[];
//~^ J08007 primitive-pattern-inconvertible
    }

    <X extends Number> boolean intToTypeVar(int i) {
        return i instanceof X;
//~^ J08007 primitive-pattern-inconvertible
    }

    <X extends String> boolean stringTypeVarToInt(X x) {
        return x instanceof int;
//~^ J08007 primitive-pattern-inconvertible
    }

    void switchPatterns(String s, int i, Integer wi) {
        switch (s) {
            case int v -> {}
//~^ J08007 primitive-pattern-inconvertible
            default -> {}
        }
        switch (i) {
            case String v -> {}
//~^ J08007 primitive-pattern-inconvertible
            default -> {}
        }
        switch (wi) {
            case byte v -> {}
//~^ J08007 primitive-pattern-inconvertible
            default -> {}
        }
    }

    boolean recordComponent(Object o) {
        return o instanceof Box(int v);
//~^ J08007 primitive-pattern-inconvertible
    }
}
