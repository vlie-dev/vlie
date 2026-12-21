fun run(g: (() -> Int)?): Int = g()
                             // ^^^ K12006
