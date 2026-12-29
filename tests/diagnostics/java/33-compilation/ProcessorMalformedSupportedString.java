//! release: 25
//! tests: J33041 supported-type-string-that-is-no-pattern
//! options: -proc:full -processor p.Malformed
//! xlint: processing
//! compilation: J33041
//! verdict: javac 25.0.5 accept h=708a9fe87fd44659 compiler.warn.proc.malformed.supported.string@0:0
// ===== file: classpath/procs/p/Malformed.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("java.lang.*,javx.lang.*")
public class Malformed extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
