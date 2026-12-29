//! tests: J06005 pattern-binding-selects-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7649599de6e831b1
// A pattern variable of a member class typed by its simple name gives its
// field's `int` to overload selection, so `assertThat(int)` is chosen and its
// result has `isZero` (spring's `DefaultHttpMessageConvertersTests`, inside a
// lambda typed against the selected method).
import java.util.function.Consumer;

class PatternOverload {
    interface Converter<T> {}

    static class Custom implements Converter<Object> {
        int processCount;
    }

    interface Builder<T extends Builder<T>> {
        T configure(Consumer<Converter<?>> configurer);
    }

    interface ClientBuilder extends Builder<ClientBuilder> {}

    static class BoolAssert {
        BoolAssert isTrue() {
            return this;
        }
    }

    static class IntAssert {
        IntAssert isZero() {
            return this;
        }
    }

    static BoolAssert assertThat(boolean actual) {
        return null;
    }

    static IntAssert assertThat(int actual) {
        return null;
    }

    void field(Object o) {
        if (o instanceof Custom custom) {
            assertThat(custom.processCount).isZero();
        }
    }

    void lambda(ClientBuilder builder) {
        builder.configure(converter -> {
            if (converter instanceof Custom custom) {
                assertThat(custom.processCount).isZero();
                custom.processCount++;
            }
        });
    }
}
