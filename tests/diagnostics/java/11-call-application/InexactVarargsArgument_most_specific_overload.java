//! tests: J11008 null-for-the-most-specific-varargs-overload
//! verdict: javac 27.0.1.1 accept h=25968ace59652dc6 compiler.warn.inexact.non-varargs.call@14:28
// `varargs(null)` applies to both overloads by fixed arity, and javac checks
// the most specific, `varargs(String...)`; mockito's JLS_15_12_2_5Test is
// the shape.
class MostSpecificOverload {
    interface Two {
        String varargs(Object... args);

        String varargs(String... args);
    }

    String run(Two two) {
        return two.varargs(null);
        //~^ J11008 null-for-the-most-specific-varargs-overload
    }
}
