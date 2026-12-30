//! tests: J10001 capture-bound-names-another-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=26a5aca36f4d8456
// The capture of `PublisherEntity<?, ?>` for `<T, P extends Publisher<T>>`
// bounds `P`'s capture by `Publisher<CAP of T>`, the capture put into the
// declared bound (JLS 5.1.10), so a diamond whose `P extends Publisher<S>`
// meets it solves `S` as that capture (spring's `MultipartBodyBuilder`, from
// a parameter and from a pattern variable).
import java.util.concurrent.Flow.Publisher;

class CaptureBounds {
    static class Entity<B> {}

    static final class PublisherEntity<T, P extends Publisher<T>> extends Entity<P> {}

    static class Builder {}

    private static class PublisherPartBuilder<S, P extends Publisher<S>> extends Builder {
        PublisherPartBuilder(String name, P body, Class<S> elementClass) {}

        PublisherPartBuilder(String name, PublisherEntity<S, P> other) {}
    }

    Builder part(String name, Object part) {
        if (part instanceof PublisherEntity<?, ?> publisherEntity) {
            PublisherPartBuilder<?, ?> builder = new PublisherPartBuilder<>(name, publisherEntity);
            return builder;
        }
        return null;
    }

    Builder direct(String name, PublisherEntity<?, ?> publisherEntity) {
        PublisherPartBuilder<?, ?> builder = new PublisherPartBuilder<>(name, publisherEntity);
        return builder;
    }
}
