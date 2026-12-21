@interface A {}

class AnnotationOnlyCastRecovery {
    static void main() {
        Object o = (@A) "";
    }
}
