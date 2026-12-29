//! verdict: javac 25.0.5 reject h=5dcb79fba56f6b71 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:21
// Each least upper bound is the raw type, whatever the order of the operands.
@SuppressWarnings({"rawtypes", "unchecked"})
class Raws<O> {
    static class Scale<T> {}

    static class Wide<X> extends Scale<String> {}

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
}
