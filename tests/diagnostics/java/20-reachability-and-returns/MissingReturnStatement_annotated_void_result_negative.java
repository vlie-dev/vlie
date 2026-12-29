//! tests: J20003 annotated-void-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=131027d5b5aa2f38
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.METHOD)
@interface OnMethod {}

@Target(ElementType.TYPE_USE)
@interface OnUse {}

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@interface OnBoth {}

class Results {
    // The annotation stands before `void`, so each method returns nothing.
    public <U> @OnMethod void method() {}

    static <U> @OnMethod @OnBoth void both() {}

    <U> @OnMethod void early(boolean b) {
        if (b) {
            return;
        }
    }

    // Before a value result the annotation also annotates the type.
    <U> @OnUse String use() {
        return "";
    }

    <U> @OnBoth int[] array() {
        return new int[0];
    }
}

interface Generic {
    <U> @OnMethod void declared();

    default <U> @OnBoth void defaulted() {}

    static <U> @OnMethod void helper() {}
}
