//! tests: J08001 nested-call-of-class-file-varargs-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b4e4ee0484355827
// A class file's variable-arity `concat` and its fixed-arity sibling
// `concat(Pub<? extends Pub<? extends T>>, int)` disagree at the second
// argument, so `Flux.error(...)` there gets no target before selection and
// joins the variable-arity method's inference, as reactor's
// `Flux.concat(mono, Flux.error(e))` does. No JDK method has this shape.
// ===== file: classpath/lib/lib/Pub.java =====
package lib;

public interface Pub<T> {}
// ===== file: classpath/lib/lib/Flux.java =====
package lib;

public class Flux<T> implements Pub<T> {
    public static <T> Flux<T> concat(Pub<? extends Pub<? extends T>> sources, int prefetch) { return null; }

    @SafeVarargs
    public static <T> Flux<T> concat(Pub<? extends T>... sources) { return null; }

    public static <T> Flux<T> error(Throwable error) { return null; }
}
// ===== file: Use.java =====
import lib.Flux;

class Use {
    Flux<String> concatenated(Flux<String> strings) {
        return Flux.concat(strings, Flux.error(new RuntimeException()));
    }

    Flux<String> errorFirst(Flux<String> strings) {
        return Flux.concat(Flux.error(new RuntimeException()), strings);
    }

    void assigned(Flux<String> strings) {
        Flux<String> all = Flux.concat(strings, Flux.error(new IllegalStateException()), strings);
    }
}
