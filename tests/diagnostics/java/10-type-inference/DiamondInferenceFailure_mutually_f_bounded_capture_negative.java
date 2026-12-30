//! tests: J10001 mutually-f-bounded-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=44495001d194bda2
// `S` and `P` name each other in their bounds, so the capture of
// `Show<?, ?>` bounds `CAP_S` by `Shape<CAP_S, CAP_P>` and `CAP_P` by
// `Para<CAP_S, CAP_P, ? extends TextRun>`, every fresh variable put into
// every declared bound at once (JLS 5.1.10). A diamond with the same bounds
// takes those captures (poi's `SlideShowExtractor`, from a call's result and
// from a parameter).
class MutualCapture {
    interface TextRun {}

    interface Shape<S extends Shape<S, P>, P extends Para<S, P, ? extends TextRun>> {}

    interface Para<S extends Shape<S, P>, P extends Para<S, P, T>, T extends TextRun> {}

    interface Show<S extends Shape<S, P>, P extends Para<S, P, ? extends TextRun>> {}

    static class Extractor<S extends Shape<S, P>, P extends Para<S, P, ? extends TextRun>> {
        Extractor(Show<S, P> show) {}
    }

    static Show<?, ?> create() {
        return null;
    }

    Extractor<?, ?> fromCall() {
        return new Extractor<>(create());
    }

    Extractor<?, ?> fromParameter(Show<?, ?> show) {
        return new Extractor<>(show);
    }
}
