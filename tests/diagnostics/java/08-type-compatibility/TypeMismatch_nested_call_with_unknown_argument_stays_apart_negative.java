//! tests: J08001 nested-call-with-unknown-argument-stays-apart
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bde908ca4de5f16a
// A nested generic call one of whose own arguments Vlie can't type keeps out
// of the enclosing call's joint solve: what that argument would have told
// its variables is missing there too, so they would resolve as if nothing
// bounded them. Here each `flatMap`'s lambda returns a generic `Stream.of()`
// beside a `Stream<Processed>` (micronaut's
// `AbstractAnnotationMetadataBuilder.getAddedStereotypes`).
import java.util.List;
import java.util.stream.Stream;

class UnknownApart<T> {
    final class Processed {}

    Stream<Processed> process(String name) {
        return null;
    }

    List<Processed> added(List<String> a, List<String> b) {
        return Stream.concat(
                a.stream().flatMap(name -> {
                    if (name.isEmpty()) {
                        return Stream.of();
                    }
                    return process(name);
                }),
                b.stream().flatMap(name -> {
                    if (name.isEmpty()) {
                        return Stream.empty();
                    }
                    return process(name);
                })
        ).toList();
    }
}
