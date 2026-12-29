//! tests: J08001 clause-arguments-of-a-parameterized-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5bccceac197cb4d9
import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

// A generic class that isn't raw keeps the arguments its clauses give its
// supertypes, wherever its type comes from: a receiver, `this`, `super`, an
// enclosing instance, a bound, a method reference's qualifier or a diamond.
class Parameterized<P> {
    static class Scale<T> {
        T unit;

        T get() {
            return null;
        }

        void put(T value) {}
    }

    static class Fixed extends Scale<String> {}

    static class Wide<X> extends Scale<String> {
        String field = unit;

        String direct() {
            put("a");
            return get();
        }

        String qualified() {
            return this.get() + super.get();
        }

        Supplier<String> references() {
            return this::get;
        }

        Supplier<String> superReference() {
            return super::get;
        }

        class Inner {
            String outer() {
                return get() + unit + Wide.this.get();
            }
        }

        Supplier<String> anonymous() {
            return new Supplier<>() {
                public String get() {
                    return Wide.this.get() + unit;
                }
            };
        }
    }

    static class Narrow<X> extends Wide<X> {
        @Override
        String get() {
            return super.get();
        }

        @Override
        void put(String value) {}
    }

    static class Between<X> extends Fixed {
        String text() {
            return get();
        }
    }

    static class Strings<X> extends ArrayList<String> {
        int length() {
            int total = 0;
            for (String s : this) {
                total += s.length();
            }
            return total;
        }
    }

    interface Parser<X> extends Function<String, Integer> {}

    static <T> T element(Scale<T> scale) {
        return scale.get();
    }

    static <W extends Wide<Integer>> String bounded(W wide) {
        String s = wide.get();
        return element(wide);
    }

    String use(Wide<?> any, Wide<P> own, Between<P> between, Strings<?> strings) {
        String a = any.get() + own.get() + between.get();
        String b = element(any);
        String c = element(between);
        for (String s : strings) {
            a += s;
        }
        String d = new Wide<P>().get() + new Wide<P>() {}.get();
        Wide<P> diamond = new Wide<>();
        String e = strings.stream().map(s -> s.trim()).findFirst().get();
        Function<Wide<P>, String> f = Wide::get;
        Parser<P> parser = s -> s.length();
        Integer i = parser.apply("a");
        String g = any.unit;
        List<String> list = strings;
        Scale<String> scale = own;
        Wide<P>.Inner inner = own.new Inner();
        class Local<L> extends Wide<L> {
            String local() {
                return get() + element(this);
            }
        }
        return new Local<P>().get() + e + f.apply(own) + inner.outer() + bounded(new Wide<>());
    }
}
