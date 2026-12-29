//! tests: K10003 java-generic-constructor-expected-type
//! verdict: kotlinc 2.4.20 reject h=61a9f35c3ba7a8dc INITIALIZER_TYPE_MISMATCH@38:27
// ===== file: zzrepro/H.java =====
package zzrepro;

public class H {
    public static class Holder extends java.util.AbstractMap<String, String> {
        private transient java.util.Collection<String> values;
        public java.util.Set<java.util.Map.Entry<String, String>> entrySet() {
            return java.util.Collections.emptySet();
        }
    }
    public static class Type<T> {}
    public static class Lower<T> extends Type<T> {
        public Lower(String name, Parser<T> parser) {}
    }
    public interface Parser<T> { Result<T> parse(String name, String value); }
    public static class Result<T> {
        public static <T> Result<T> valid(String raw, T parsed) { return null; }
        public static <T> Result<T> invalid(String raw, String message) { return null; }
    }
}
// ===== file: c10/java_constructor.kt =====
package c10
import zzrepro.H

enum class Mode { A }
val mode: H.Type<Mode> =
    H.Lower(
        "mode",
        { _: String, value: String ->
            Mode.entries.find { it.name == value }?.let { H.Result.valid(value, it) }
                ?: H.Result.invalid(value, "unknown")
        },
    )

// A conflicting explicit type argument still makes the initializer invalid.
val wrong: H.Type<String> = H.Lower<Mode>("mode", { _, value -> H.Result.valid(value, Mode.A) }) //~ K08001
