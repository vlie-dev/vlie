//! tests: J15002 enum-constant-field-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ed1b168de17c4620
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.FIELD)
@interface OnField {}

@Target(ElementType.METHOD)
@interface OnMethod {}

@Target(ElementType.TYPE_USE)
@interface OnTypeUse {}

enum Level {
    @OnField LOW(1),
    @OnField MEDIUM(2) {
        @OnMethod
        @Override
        int weight() {
            return 20;
        }

        @OnField int extra;
    },
    @OnTypeUse HIGH(3);

    private final int value;

    Level(int value) {
        this.value = value;
    }

    int weight() {
        return value;
    }
}
