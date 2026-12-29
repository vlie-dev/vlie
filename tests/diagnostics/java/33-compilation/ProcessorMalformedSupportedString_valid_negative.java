//! release: 25
//! tests: J33041 supported-type-strings-that-are-patterns
//! options: -proc:full -processor p.WellFormed
//! xlint: processing
//! expect: none
//! verdict: javac 25.0.5 accept h=d7acb205ecd218b4
// ===== file: classpath/procs/p/WellFormed.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes({"java.lang.*", "java.base/java.lang.Deprecated"})
public class WellFormed extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return false;
    }
}
// ===== file: Use.java =====
class Use {
}
