//! tests: J15014 allowed-element-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8609935ade774972
import java.lang.annotation.ElementType;

@interface Settings {
    int count();

    String name();

    Class<?> type();

    ElementType kind();

    Deprecated marker();

    long[] values();
}
