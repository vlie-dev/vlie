//! tests: J15040 element-default-value
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8235ee2aea638a2f
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@interface Nested {}

@Target({ElementType.METHOD})
@interface Holder {
    Nested nested() default @Nested;

    Nested[] many() default {@Nested, @Nested};
}
