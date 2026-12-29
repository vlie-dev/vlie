//! tests: J11002 unresolved-argument-leaves-the-call-unknown
//! verdict: javac 25.0.5 reject h=f74d0bbc76f812f3 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@64:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@69:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@74:44 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@79:39
// An argument whose type didn't resolve fits every overload, so none of them
// is the one the call invokes and javac gives the call no type: the
// unresolved name is the one error, whichever overload a chained call would
// need. Overloads with one result type leave no doubt about it.
import java.util.function.Predicate;

class ErrorArgument {
    static class ObjectAssert<T> {
        ObjectAssert<T> extracting(String name) {
            return this;
        }

        void isEqualTo(Object expected) {}
    }

    static class StringAssert {
        StringAssert extracting(int index) {
            return this;
        }

        StringAssert extracting(int from, int to) {
            return this;
        }
    }

    static class PredicateAssert<T> {}

    interface AssertProvider<T> {
        T assertThat();
    }

    static StringAssert assertThat(String actual) {
        return null;
    }

    static <T> PredicateAssert<T> assertThat(Predicate<T> actual) {
        return null;
    }

    static <T extends Comparable<? super T>> StringAssert assertThat(T actual) {
        return null;
    }

    static <T> T assertThat(AssertProvider<T> actual) {
        return null;
    }

    static <T> ObjectAssert<T> assertThat(T actual) {
        return null;
    }

    static class Overloads {
        ObjectAssert<String> on(Object actual) {
            return null;
        }

        StringAssert on(String actual) {
            return null;
        }
    }

    void bare(MissingType suite) {
           // ^^^^^^^^^^^ J06007 unresolved-argument-leaves-the-call-unknown
        assertThat(suite).extracting("name").isEqualTo("My_Suite");
    }

    void throughAClass(MissingType suite) {
                    // ^^^^^^^^^^^ J06007 unresolved-argument-leaves-the-call-unknown
        ErrorArgument.assertThat(suite).extracting("name").isEqualTo("My_Suite");
    }

    void mostSpecific(Overloads overloads, MissingType suite) {
                                        // ^^^^^^^^^^^ J06007 unresolved-argument-leaves-the-call-unknown
        overloads.on(suite).extracting("name").isEqualTo("My_Suite");
    }

    int oneResult(StringBuilder text, MissingType suite) {
                                   // ^^^^^^^^^^^ J06007 unresolved-argument-leaves-the-call-unknown
        return text.append(suite).append("name").length();
    }
}
