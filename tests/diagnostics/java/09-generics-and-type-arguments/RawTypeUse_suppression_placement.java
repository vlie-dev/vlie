//! tests: J09010 beside-suppression-annotation
//! xlint: rawtypes
//! release: 17
//! verdict: javac 27.0.1.1 accept h=2cbf6a2d1093416f compiler.warn.raw.class.use@7:57 compiler.warn.raw.class.use@7:57 compiler.warn.raw.class.use@21:57
import java.util.List;

record Pair(@SuppressWarnings("rawtypes") List covered, List next) {}
//                                                      ^^^^ J09010 beside-suppression-annotation

record Computed(@SuppressWarnings(Computed.RAW) List covered) {
    static final String RAW = "rawtypes";
}

class Placement {
    static final String RAW = "rawtypes";

    <T> @SuppressWarnings(RAW) List afterTypeParameters() {
        return null;
    }

    void parameter(@SuppressWarnings(RAW) List covered, List next) {}
//                                                      ^^^^ J09010 beside-suppression-annotation

    void inBody(List<?>[] lists) {
        class Local {
            <T> @SuppressWarnings(RAW) List afterTypeParameters() {
                return null;
            }
        }
        for (@SuppressWarnings(RAW) List covered : lists) {}
    }
}
