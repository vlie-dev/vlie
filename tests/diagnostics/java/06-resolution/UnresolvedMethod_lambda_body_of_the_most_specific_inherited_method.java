//! tests: J06005 lambda-body-of-the-most-specific-inherited-method
//! verdict: javac 27.0.1.1 reject h=d441a7240b4596cb compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@25:30
// A call through a receiver that inherits two abstract `build`s of one
// signature selects the one with the most specific return type (JLS
// 15.12.2.5) and attributes its lambda once, so a missing method the
// lambda's body calls is still reported.
import java.util.function.Function;

interface Response {}

interface GetResponse extends Response {}

interface Builder {
    <X> Response build(Function<String, X> f);
}

interface Sdk<T> {
    <X> T build(Function<String, X> f);
}

interface GetBuilder extends Builder, Sdk<GetResponse> {}

class Use {
    GetResponse run(GetBuilder b) {
        return b.build(s -> s.nope());
//~^ J06005 lambda-body-of-the-most-specific-inherited-method
    }
}
