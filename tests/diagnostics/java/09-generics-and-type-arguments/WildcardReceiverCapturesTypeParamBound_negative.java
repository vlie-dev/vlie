//! expect: none
//! verdict: javac 27.0.1.1 accept h=510fab0b6e182990
// JLS 5.1.10: a wildcard type argument capture-converts to the type
// parameter's own declared bound, not to `Object`. A self-typed builder
// reached through `Builder<?, ?>` is where that matters: every `B`-returning
// step used to answer `Object`, so the rest of the chain lost its receiver
// and each following call reported J06005 — jackson's
// `newMapperBuilder().disable(f).build()` shape.
class Mapper {}

abstract class Builder<M extends Mapper, B extends Builder<M, B>> {
    public abstract M build();
    @SuppressWarnings("unchecked")
    protected final B self() { return (B) this; }
    public B disable(String feature) { return self(); }
}

public class WildcardReceiverCapturesTypeParamBound_negative {
    static Builder<?, ?> newBuilder() { return null; }

    void direct() { Mapper m = newBuilder().build(); }
    void chained() { Mapper m = newBuilder().disable("a").disable("b").build(); }
}
