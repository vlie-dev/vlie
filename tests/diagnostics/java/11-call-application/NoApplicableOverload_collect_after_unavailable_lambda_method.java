//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J10002 rejected-overload-recovery
//! verdict: javac 27.0.1.1 reject h=3dce906d9a6a74c8 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@11:37 compiler.err.cant.apply.symbols(-,kindname.method)@12:17
import java.util.List;
import java.util.stream.Collectors;

class FormattedCollect {
    String render(List<String> values) {
        return values.stream()
                .map(value -> "[%s]".formatted(value)) //~ J06005 method-missing-on-jdk-type
                .collect(Collectors.joining(", ", "[", "]")); //~ J11002 collect-after-unavailable-lambda-method
    }
}
