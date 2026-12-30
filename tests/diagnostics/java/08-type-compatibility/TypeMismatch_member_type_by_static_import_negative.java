//! tests: J08001 member-type-by-static-import
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ec0192a34ca5b02e
// ===== file: io/Factory.java =====
package io;

public interface Factory<S, T> {
    T expected(T data);

    interface SourceFactory<S, T> extends Factory<S, T> {
        S createSource(T data);
    }

    interface CharSourceFactory extends SourceFactory<CharSequence, String> {}
}
// ===== file: io/Factories.java =====
package io;

import static io.Factory.CharSourceFactory;

public class Factories {
    public static CharSourceFactory strings() {
        return new StringSourceFactory();
    }

    static CharSequence source(CharSourceFactory factory) {
        return factory.createSource(factory.expected("x"));
    }

    private static class StringSourceFactory implements CharSourceFactory {
        @Override
        public CharSequence createSource(String data) {
            return data;
        }

        @Override
        public String expected(String data) {
            return data;
        }
    }
}
