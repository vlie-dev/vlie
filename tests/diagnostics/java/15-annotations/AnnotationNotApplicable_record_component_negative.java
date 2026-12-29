//! tests: J15002 record-component-propagated-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a9017002f6cad3df
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.FIELD)
@interface OnField {}

@Target(ElementType.METHOD)
@interface OnMethod {}

@Target({ElementType.FIELD, ElementType.PARAMETER})
@interface OnParameter {}

@Target(ElementType.RECORD_COMPONENT)
@interface OnComponent {}

record Point(@OnField int x, @OnMethod int y, @OnParameter int z, @OnComponent int w) {}
