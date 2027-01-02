package sample;
import java.io.IOException;
import java.io.Writer;
import java.util.Set;
import javax.annotation.processing.*;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.*;
@SupportedAnnotationTypes("*")
public class Processor extends AbstractProcessor {
    public SourceVersion getSupportedSourceVersion() { return SourceVersion.latestSupported(); }
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment round) {
        for (Element element : round.getRootElements()) {
            String name = element.getSimpleName().toString();
            if (!name.equals("Lib") && !name.equals("App") && !name.equals("KApp")) continue;
            try (Writer writer = processingEnv.getFiler()
                    .createSourceFile("sample.Generated" + name).openWriter()) {
                writer.write("package sample; public class Generated" + name + " {}");
            } catch (IOException e) { throw new RuntimeException(e); }
        }
        return false;
    }
}
