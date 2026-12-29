//! tests: J11006 functional-interface-subtype-is-more-specific
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c32dd90addb38da9
// AssertJ's `satisfies` takes a `Consumer` or a `ThrowingConsumer`, and
// `ThrowingConsumer` extends `Consumer`. The implicitly typed lambda leaves
// both applicable and is compared by subtyping, so the `ThrowingConsumer`
// overload is more specific and is chosen (JLS 15.12.2.5).
import java.util.function.Consumer;

class FunctionalInterfaceSubtypeIsMoreSpecific {
    interface ThrowingConsumer<T> extends Consumer<T> {
        @Override
        default void accept(T value) {
            try {
                acceptThrows(value);
            } catch (Throwable e) {
                throw new RuntimeException(e);
            }
        }

        void acceptThrows(T value) throws Throwable;
    }

    static class Assert<A> {
        Assert<A> satisfies(Consumer<? super A> requirement) {
            return this;
        }

        Assert<A> satisfies(ThrowingConsumer<? super A> requirement) {
            return this;
        }
    }

    static <A> Assert<A> assertThat(A actual) {
        return new Assert<>();
    }

    void use() {
        assertThat("value").satisfies(v -> v.isEmpty());
        assertThat("value").satisfies(v -> {
            if (v.isEmpty()) {
                throw new Exception("empty");
            }
        });
    }
}
