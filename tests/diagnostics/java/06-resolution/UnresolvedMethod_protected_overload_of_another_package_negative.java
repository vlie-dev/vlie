//! tests: J06005 protected-overload-of-another-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=26d1a25f49c5438b
// A protected method of another package is accessible only in a subclass of
// its class (JLS 6.6.2), so a call from elsewhere has no such candidate:
// `extracting(a, b)` takes the public `extracting(Function...)`, whose
// `List<Object>` has `size()`, and not the protected two-parameter
// overload, which the loose phase would otherwise select first (REQ-6898).
// junit's AssertJ `.extracting(TestDescriptor::getUniqueId, ..)` on a
// collection assert is the shape.
// ===== file: lib/Assert.java =====
package lib;

import java.util.List;
import java.util.function.Function;

public class Assert<T> {
    protected String extracting(Function<? super T, ?> extractor, Function<Object, String> factory) {
        return "";
    }

    @SafeVarargs
    public final List<Object> extracting(Function<? super T, ?>... extractors) {
        return null;
    }
}
// ===== file: app/Use.java =====
package app;

import lib.Assert;

class Use {
    int size(Assert<String> asserted) {
        return asserted.extracting(String::length, String::trim).size();
    }
}
