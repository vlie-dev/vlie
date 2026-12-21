//! verdict: javac 25.0.5 reject h=09532366b2c5f778 compiler.err.annotation.type.not.applicable@4:1
import java.lang.annotation.*;
@Target({ElementType.FIELD, ElementType.PARAMETER}) @interface FieldOrParam {}
@FieldOrParam class C {}
//~^ J15002 type-not-targeted
