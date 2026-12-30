//! tests: K10006 qualified-generic-constructor-lambda
//! verdict: kotlinc 2.4.20 accept h=d942dab5381bb613
//! at: K46001@27:63 K46001@28:47
// ===== file: classpath/lib/p/Factory.java =====
package p;

public class Factory {
    public interface Mapper<T> { T map(T input); }
    public static class Pipeline<T> {
        public Pipeline(Mapper<T> mapper) {}
        public Pipeline(T seed, Mapper<T> mapper) {}
    }
    public static class Type<T> {}
    public static class Lower<T> extends Type<T> {
        public Lower(String name, String description, Parser<T> parser) {}
    }
    public interface Parser<T> { Result<T> parse(String name, String value); }
    public static class Result<T> {
        public static <T> Result<T> valid(String raw, T parsed) { return null; }
        public static <T> Result<T> invalid(String raw, String message) { return null; }
    }
}
// ===== file: p/Client.kt =====
package p

// A class argument can come from the expected result or an ordinary argument.
val fromTarget: Factory.Pipeline<String> = Factory.Pipeline { it.substring(1) }
val fromArgument = Factory.Pipeline("seed") { it.substring(1) }
val fromArgumentType: Factory.Pipeline<String> = fromArgument

class Outer {
    class Box<T>(val map: (T) -> T)
}
val kotlinBox: Outer.Box<String> = Outer.Box { it.substring(1) }

// The return type of a class-file SAM can itself be generic.
enum class Mode { ON }
val parsed: Factory.Type<Mode> = Factory.Lower(
    "mode", "description",
    { _: String, value: String ->
        Mode.entries.find { it.name == value }?.let { Factory.Result.valid(value, it) }
            ?: Factory.Result.invalid(value, "unknown")
    },
)
