//! tests: J06001 declaration-names-type-of-missing-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5c460f9870488dc0
// ===== file: a/API.java =====
package a;
public class API {
    public static <T> Match<T> Match(T value) { return new Match<>(value); }
    public static final class Match<T> {
        Match(T value) {}
        public static final class Case<T, R> {}
    }
}
// ===== file: Main.java =====
import static a.API.Match;
class Main {
    void map(Match.Case<? extends Throwable, ? extends Throwable> c) {}
    Match<String> make() { return Match("x"); }
}
