//! tests: J01073 annotated-type-argument-with-array-value
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a7b942096036ed2c
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

@Target(ElementType.TYPE_USE)
@interface TypeAnnotation {
    int[] integers() default {};

    String[] strings() default {};

    Inner[] inners() default {};
}

@interface Inner {
    String value();
}

class Holder<T> {
    List<@TypeAnnotation(integers = {1}) T> field2;
    List<@TypeAnnotation(strings = {""}) T> field4;

    <U> boolean locals() {
        List<@TypeAnnotation(integers = {1}) T> local2;
        List<@TypeAnnotation(strings = {""}) U> local4;
        List<@TypeAnnotation(inners = {@Inner("")}) T> local6;
        int a = 1;
        int b = 2;
        return a < b && b > a;
    }
}
