//! verdict: javac 27.0.1.1 reject h=4e7fb17c956b6cb8 compiler.err.cant.resolve.args(-,kindname.constructor)@19:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:21 compiler.err.cant.resolve.args(-,kindname.constructor)@22:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:28 compiler.err.cant.resolve.args(-,kindname.constructor)@25:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:29
class Pair {
    <T> Pair(T first, Integer second) {
    }
}

class Holder<T> {
    Holder(T value) {
    }
}

class Counter<T> {
    Counter(Integer start) {
    }
}

class Factory {
    void make() {
        new Pair(1, "two") {};
//      ^ J11015 generic-constructor-concrete-parameter
//                  ^ J11003
        new Holder<String>(1) {};
//      ^ J11015 parameterized-class
//                         ^ J11003
        new Counter<String>("one") {};
//      ^ J11015 parameterized-class
//                          ^ J11003
    }
}
