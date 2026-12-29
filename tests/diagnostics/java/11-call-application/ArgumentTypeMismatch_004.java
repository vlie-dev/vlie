//! verdict: javac 27.0.1.1 reject h=848b71281f359c43 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:15
class Box<T> { void put(T t) {} }

class C {
    void f(Box<Integer> b, Box<? extends Number> w) {
        b.put("x");
//            ^^^ J11003 receiver-type-argument
        w.put(1);
//            ^ J11003 captured-wildcard-receiver
    }
}
