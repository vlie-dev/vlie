//! tests: J10002 wildcard-argument-capture-reaches-the-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ebd86e6ab0c3050c
// A `Pub<?>` argument decides `T`, and the lambda's parameter is the capture of
// that wildcard, kept until resolution, never closed to its bound `Object`
// before the lambda is typed (JLS 5.1.10, 18.5.2.2; micronaut's
// `PythonProxyCreator`, spring's `AnnotationUtils`).
import java.util.function.Function;

class WildcardArgumentCaptureReachesTheLambda {
    interface Pub<T> {}

    static final class Pubs {
        static <T, R> Pub<R> map(Pub<T> publisher, Function<T, R> mapper) {
            return null;
        }
    }

    Object unbox(Object value) {
        return value;
    }

    void statement(Pub<?> pub) {
        Pubs.map(pub, value -> unbox(value));
    }

    void assignment(Pub<?> pub) {
        Object mapped = Pubs.map(pub, value -> unbox(value));
    }

    Object switchArm(Object result) {
        return switch (result) {
            case Pub<?> pub -> Pubs.map(pub, value -> unbox(value));
            default -> result;
        };
    }

    Object exact(Pub<String> pub) {
        return Pubs.map(pub, value -> unbox(value));
    }
}
