//! tests: J01001 annotated-type-in-statement
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7f3e7ffb7fb6d580
import java.io.Serializable;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.Map;

class Segments<T> {
    @Target(ElementType.TYPE_USE)
    @interface A {
        int value() default 0;
    }

    class In {
        In(int i) {}
    }

    void m(Segments<String> s, Object o, Map<String, String> map) {
        Segments<String>.@A In declared = s.new @A In(1);
        Segments<String>.@A(2) In @A [] array = null;
        Object anonymous = s.new @A In(2) {};
        Object both = (@A Comparable<@A String> & @A(1) Serializable) o;
        Runnable lambda = (@A Runnable & java.io.@A Serializable) () -> {};
        for (Map.@A Entry<@A String, String> entry : map.entrySet()) {}
        for (java.util.Map.@A(3) Entry<String, String> entry : map.entrySet()) {}
        for (Segments<String>.@A In @A [] row : (Segments<String>.In[][]) null) {}
    }
}
