//! verdict: javac 27.0.1.1 reject h=b676c89ca334d93b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:29
// Capturing an F-bounded parameter decodes its self-bound placeholder to the
// capture itself rather than leaking an internal type-parameter index.
class Box<E extends Enum<E>> {
    E value() {
        return null;
    }
}

class Use {
    void m(Box<?> box) {
        String s = box.value();
        //~^ J08001 f-bounded-capture
    }
}
