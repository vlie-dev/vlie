//! tests: J10002 joined-call-beside-unknown-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=284a43cd0657db34
// A nested generic call whose own receiver's element type Vlie leaves
// unknown still solves with the enclosing call (JLS 18.5.2): what it doesn't
// know bounds nothing, and the enclosing call's `T` decides its result
// (micronaut's `AbstractBeanResolutionContext`, `traceBeanCollection(type,
// qualifier, registrations.stream().map(BeanRegistration::getBean)
// .collect(Collectors.toList()))`).
import java.util.Collection;
import java.util.stream.Collectors;

class JoinedBesideUnknown {
    interface Argument<T> {}

    static class Registration<T> {
        T getBean() {
            return null;
        }
    }

    static <T> void trace(Argument<T> type, Collection<T> beans) {}

    <T> void run(Argument<T> type, Collection<Registration<T>> registrations) {
        trace(type, registrations.stream().map(Registration::getBean).collect(Collectors.toList()));
    }
}
