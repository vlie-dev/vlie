//! tests: J10002 upper-bounds-with-a-glb
//! expect: none
//! verdict: javac 27.0.1.1 accept h=13009f737ab4a650
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

@Target(ElementType.TYPE_USE)
@interface NonNull {}

@Target(ElementType.TYPE_USE)
@interface Nullable {}

class Loaders {
    <S extends @NonNull Number> void load(S value, List<? super S> sink) {}

    <S> void both(List<? super S> first, List<? super S> second) {}

    void run(Integer value, List<Integer> ints, List<@Nullable Integer> nullableInts,
            List<@NonNull Number> numbers) {
        load(value, ints);
        load(value, nullableInts);
        both(nullableInts, numbers);
    }
}
