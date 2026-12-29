//! release: 25
//! tests: J33040 wildcard-beside-another-supported-type
//! options: -proc:full -processor p.Both
//! xlint: processing
//! compilation: J33040
//! verdict: javac 25.0.5 accept h=197d1538560e4efb compiler.warn.proc.redundant.types.with.wildcard@0:0
// ===== file: classpath/procs/p/Both.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes({"java.base/java.lang.SuppressWarnings", "*"})
public class Both extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
