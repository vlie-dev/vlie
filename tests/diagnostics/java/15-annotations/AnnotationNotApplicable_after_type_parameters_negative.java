//! tests: J15002 after-type-parameters-targeted
//! expect: none
//! verdict: javac 27.0.1.1 accept h=95692c6b8cea4965
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.METHOD)
@interface OnMethod {}

@Target(ElementType.TYPE_USE)
@interface OnUse {}

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@interface OnBoth {}

@interface Anywhere {}

class Holder {
    // A method target admits the annotation before a value result or `void`.
    public <U> @OnMethod String method() {
        return "";
    }

    <U> @OnMethod void nothing() {}

    // A type-use target admits it before a value result.
    <U> @OnUse String use() {
        return "";
    }

    <U> @OnBoth void both() {}

    <U> @Anywhere void anywhere() {}
}

interface Generic {
    <U> @OnMethod void declared();

    default <U> @OnBoth String defaulted() {
        return "";
    }
}
