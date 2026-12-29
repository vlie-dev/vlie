//! release: 25
//! tests: J33040 wildcard-alone
//! options: -proc:full -processor p.All
//! xlint: processing
//! expect: none
//! verdict: javac 25.0.5 accept h=fc46541ff79524c6
// ===== file: classpath/procs/p/All.java =====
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
public class All extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
