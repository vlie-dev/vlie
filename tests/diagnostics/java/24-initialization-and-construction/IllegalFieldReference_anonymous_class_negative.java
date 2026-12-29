//! tests: J24001 reference-in-anonymous-class-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=47445572c89af0ee
// JLS §8.3.3: the forward-reference restriction applies only to a use
// reached directly from the initializer's own textual flow in the same
// class. A reference inside an anonymous class's own method body — even
// when that anonymous class is instantiated as part of an earlier field's
// initializer — runs later, not as part of this field's own
// initialization, and is exempt. Mockito's own JUnit `@Rule` idiom: a
// `RuleChain` field wraps an anonymous `Statement` whose `evaluate()` reads
// a field declared later in the class.
interface Statement {
    void evaluate();
}

class Chain {
    static Chain around(Statement s) {
        return new Chain();
    }
}

class T {
    final Chain chain =
            Chain.around(
                    new Statement() {
                        @Override
                        public void evaluate() {
                            System.out.println(mock);
                        }
                    });

    Object mock;
}
