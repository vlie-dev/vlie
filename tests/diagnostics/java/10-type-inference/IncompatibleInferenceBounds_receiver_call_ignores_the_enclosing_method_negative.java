//! tests: J10002 receiver-call-ignores-the-enclosing-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6b1f721b47e9fe8f
import java.util.function.BiFunction;

interface Client {
    UriSpec<?> get();

    interface UriSpec<S extends Spec<S>> extends Spec<S> {
        S uri(String uri);
    }

    interface Spec<S extends Spec<S>> {
        S header(String name, String value);

        default <T> T exchange(Exchange<T> exchange) {
            return null;
        }

        interface Exchange<T> {
            T exchange(String request, String response);
        }
    }
}

class Probe {
    Client client;

    void exchange(BiFunction<Integer, Integer, Integer> unrelated) {
        String header = client.get().uri("/g").header("a", "b").exchange((request, response) -> response);
        String uri = client.get().uri("/g").exchange((request, response) -> response);
        String direct = client.get().header("a", "b").exchange((request, response) -> response);
    }
}
