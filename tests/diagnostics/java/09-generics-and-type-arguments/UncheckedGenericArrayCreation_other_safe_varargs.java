//! tests: J09016 other-safe-varargs-annotation
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=164f32f16a9b8359 compiler.warn.unchecked.generic.array.creation@17:13 compiler.warn.unchecked.generic.array.creation@29:21
import java.util.List;

@interface SafeVarargs {}

class Calls {
    @SafeVarargs
    @SuppressWarnings("unchecked")
    static void take(List<String>... ls) {}

    @java.lang.SafeVarargs
    static void trusted(List<String>... ls) {}

    void run(List<String> a) {
        take(a);
        //~^ J09016 other-safe-varargs-annotation
        trusted(a);
        class Local {
            @SafeVarargs
            @SuppressWarnings("unchecked")
            final void each(List<String>... ls) {}

            @java.lang.SafeVarargs
            final void trusted(List<String>... ls) {}

            void again() {
                each(a);
                //~^ J09016 other-safe-varargs-annotation
                trusted(a);
            }
        }
    }
}
