//! verdict: javac 27.0.1.1 reject h=6c9dce7dcac58d8c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:21
// Each argument's type is capture-converted on its own, so an argument read
// through a wildcard is no subtype of the receiver's capture of the same
// wildcard.
import java.util.List;

class Captures {
    static class Box<T> {
        void put(Box<? extends T> other) {}
        void set(T value) {}
        T get() { return null; }
    }

    void use(Box<?> any, Box<? extends Number> numbers, List<?> list) {
        any.put(any);
        //~^ J11003 captured-argument-meets-receiver-capture
        numbers.put(numbers);
        //~^ J11003 captured-argument-meets-receiver-capture
        any.set(any.get());
        //~^ J11003 captured-argument-meets-receiver-capture
        list.addAll(list);
        //~^ J11003 captured-argument-meets-receiver-capture
    }
}
