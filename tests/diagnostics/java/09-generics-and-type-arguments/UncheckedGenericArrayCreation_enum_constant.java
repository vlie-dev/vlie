//! tests: J09016 enum-constant
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=50d05574ed4b4161 compiler.warn.unchecked.generic.array.creation@12:5 compiler.warn.unchecked.generic.array.creation@14:8 compiler.warn.unchecked.generic.array.creation@16:10 compiler.warn.unchecked.varargs.non.reifiable.type@19:48 compiler.warn.unchecked.generic.array.creation@25:8 compiler.warn.unchecked.generic.array.creation@27:8 compiler.warn.unchecked.varargs.non.reifiable.type@30:30
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

interface Feature<T> {
}

enum Feature1 implements Feature<Collection<?>> {
    ONE,
//  ^ J09016 enum-constant
    TWO(Feature1.ONE),
//     ^ J09016 enum-constant
    THREE(Feature1.ONE, Feature1.TWO);
//       ^ J09016 enum-constant

    Feature1(Feature<? super Collection<?>>... implied) {
//                                             ^ J09015
    }
}

enum Feature2 {
    ONE(new ArrayList<String>()),
//     ^ J09016 enum-constant
    TWO(new ArrayList<String>(), new ArrayList<String>());
//     ^ J09016 enum-constant

    Feature2(List<String>... lists) {
//                           ^ J09015
    }
}
