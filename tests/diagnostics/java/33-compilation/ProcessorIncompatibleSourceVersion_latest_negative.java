//! release: 25
//! tests: J33039 supported-source-version-at-the-source-level
//! options: -proc:only -processor p.Current
//! expect: none
//! verdict: javac 25.0.5 accept h=65a0222ee2f4f745
// ===== file: classpath/procs/p/Current.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("*")
public class Current extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
