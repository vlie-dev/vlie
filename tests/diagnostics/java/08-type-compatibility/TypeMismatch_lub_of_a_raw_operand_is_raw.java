//! verdict: javac 27.0.1.1 reject h=068b8a74cd51b008 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@34:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@36:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@38:22
// Each least upper bound is the raw type, whatever the order of the operands.
@SuppressWarnings({"rawtypes", "unchecked"})
class Raws<O> {
    static class Scale<T> {}

    static class Wide<X> extends Scale<String> {}

    static class Fixed extends Scale<String> {}

    static class Between<X> extends Fixed {}

    static class Child extends Between {}

    static class Other extends Scale<String> {}

    static <T> T pick(T a, T b) {
        return a;
    }

    void raws(Wide raw, Wide<Integer> integer, Other other) {
        var a = pick(raw, integer);
        int first = a; //~ J08001 lub-of-a-raw-operand-is-raw
        var b = pick(integer, raw);
        int second = b; //~ J08001 lub-of-a-raw-operand-is-raw
        var c = pick(raw, other);
        int third = c; //~ J08001 lub-of-a-raw-operand-is-raw
    }

    void rawAncestor(Child child, Other other, Scale<String> scale) {
        var a = pick(child, other);
        int first = a; //~ J08001 lub-of-a-raw-operand-is-raw
        var b = pick(other, child);
        int second = b; //~ J08001 lub-of-a-raw-operand-is-raw
        var c = pick(child, scale);
        int third = c; //~ J08001 lub-of-a-raw-operand-is-raw
        var d = pick(scale, child);
        int fourth = d; //~ J08001 lub-of-a-raw-operand-is-raw
    }
}
