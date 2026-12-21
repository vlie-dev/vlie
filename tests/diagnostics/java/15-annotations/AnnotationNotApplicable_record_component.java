//! tests: J15002 record-component-not-targeted
//! verdict: javac 25.0.5 reject h=0298f618155dc43d compiler.err.annotation.type.not.applicable@12:14 compiler.err.annotation.type.not.applicable@15:14
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE)
@interface OnType {}

@Target(ElementType.LOCAL_VARIABLE)
@interface OnLocal {}

record Typed(@OnType int value) {}
//~^ J15002 record-component-not-targeted

record Local(@OnLocal int value) {}
//~^ J15002 record-component-not-targeted
