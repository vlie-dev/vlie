//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=c6e96e71f0b52a53 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@10:39 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@15:22
import java.lang.reflect.Array;

// An `Object` cast to an array of a type variable is a downcast the run time
// checks only as far as the array's class (JLS 4.10.3, 5.1.6.2), as
// micronaut's `(E[]) Array.newInstance(enumType, 0)` is.
class ArrayCasts {
    <E extends Enum<E>> E[] values(Class<E> type) {
        return (E[]) Array.newInstance(type, 0);
        //~^ J09012 array-of-type-variable
    }

    <E> E[] plain(Object array) {
        return (E[]) array;
        //~^ J09012 array-of-type-variable
    }

    String[] strings(Object array) {
        return (String[]) array;
    }

    int[] ints(Cloneable array) {
        return (int[]) array;
    }
}
