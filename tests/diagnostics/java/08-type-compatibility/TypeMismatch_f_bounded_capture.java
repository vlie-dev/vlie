//! verdict: javac 25.0.5 reject h=45fb2b5d2c0755b6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:29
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
        //~^ J08001
    }
}
