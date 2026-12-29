//! tests: J10002 joined-call-beside-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=baabdce270086073
// A generic call whose nested generic argument joins it sits beside a method
// reference typed against the call's parameter before the joint solve: the
// reference's parameter echoes that earlier answer and bounds nothing, its
// result still bounds `R` (micronaut's `HttpClientIntroductionAdvice`,
// `Publishers.map(sse.eventStream(request, type, errorType), Event::getData)`).
import java.util.function.Function;

class JoinedBesideReference {
    interface Publisher<T> {}

    interface Argument<T> {}

    interface Request<B> {}

    interface Event<T> {
        T getData();
    }

    interface Client {
        <I, B> Publisher<Event<B>> eventStream(Request<I> request, Argument<B> eventType, Argument<?> errorType);
    }

    interface Flux<T> extends Publisher<T> {
        <R> Flux<R> flatMap(Function<? super T, ? extends Publisher<? extends R>> mapper);
    }

    static final class Publishers {
        static <T, R> Publisher<R> map(Publisher<T> publisher, Function<T, R> mapper) {
            return null;
        }
    }

    Publisher<Object> direct(Client client, Request<?> request, Argument<?> type, Argument<?> errorType) {
        return Publishers.map(client.eventStream(request, type, errorType), Event::getData);
    }

    Flux<Object> chained(Flux<Request<?>> requests, Object client, Argument<?> type, Argument<?> errorType) {
        return requests.flatMap(request -> {
            if (client instanceof Client sse) {
                return Publishers.map(sse.eventStream(request, type, errorType), Event::getData);
            }
            return null;
        });
    }
}
