//! verdict: javac 27.0.1.1 reject h=f3b3515e181038c8 compiler.err.annotation.type.not.applicable.to.type@9:10 compiler.err.annotation.type.not.applicable.to.type@11:12 compiler.err.annotation.type.not.applicable.to.type@14:20
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;
class Holder {
    @interface Plain {}
    @Target(ElementType.FIELD)
    @interface OnField {}
    List<@Plain String> names;
    //~^ J15040 no-target-in-type-argument
    String @OnField [] values;
    //~^ J15040 declaration-target-on-array-type
    Object make() {
        return new @Plain Object();
        //~^ J15040 no-target-in-object-creation
    }
}
