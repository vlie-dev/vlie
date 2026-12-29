//! tests: J15002 enum-constant-not-targeted
//! verdict: javac 27.0.1.1 reject h=bff89ec0f8c5610c compiler.err.annotation.type.not.applicable@16:5 compiler.err.annotation.type.not.applicable@18:5 compiler.err.annotation.type.not.applicable@20:5
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE)
@interface OnType {}

@Target(ElementType.METHOD)
@interface OnMethod {}

@Target(ElementType.PARAMETER)
@interface OnParameter {}

enum Color {
    @OnType RED,
//~^ J15002 enum-constant-not-targeted
    @OnMethod GREEN,
//~^ J15002 enum-constant-not-targeted
    @OnParameter BLUE { }
//~^ J15002 enum-constant-not-targeted
}
