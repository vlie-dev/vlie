// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.lang.reflect.InvocationTargetException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import org.jetbrains.kotlin.cli.jvm.K2JVMCompiler;
import org.jetbrains.kotlin.config.JvmTarget;

/**
 * Runs one kotlinc compilation per line of standard input in one JVM, so that
 * recording many verdicts starts the compiler once. A line holds the compiler's
 * arguments separated by tabs. The answer is the compiler's output, then a line
 * that starts with U+0001 and names the exit code. The argument "newest" stands
 * for the newest bytecode target that this JDK and the compiler both know.
 */
public class KotlinVerdict {
    /**
     * Makes a kotlinc start on a JDK made after it. The compiler refuses a Java
     * version it doesn't know, though it reads that JDK's classes. A compiler
     * without the method asked here has no such limit.
     */
    private static void stateKnownJavaVersion() throws ReflectiveOperationException {
        try {
            Class.forName("com.intellij.util.lang.JavaVersion").getMethod("current").invoke(null);
        } catch (ClassNotFoundException | NoSuchMethodException unlimited) {
            return;
        } catch (InvocationTargetException unknown) {
            System.setProperty("java.version", "24");
            System.setProperty("java.runtime.version", "24");
        }
    }

    public static void main(String[] args) throws IOException, ReflectiveOperationException {
        System.setProperty("kotlin.environment.keepalive", "true");
        stateKnownJavaVersion();
        var answers = new PrintStream(new FileOutputStream(FileDescriptor.out), true, StandardCharsets.UTF_8);
        System.setOut(System.err);
        var target = Runtime.version().feature();
        while (JvmTarget.Companion.fromString(String.valueOf(target)) == null) target--;
        var newest = String.valueOf(target);
        var requests = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (var line = requests.readLine(); line != null; line = requests.readLine()) {
            var bytes = new ByteArrayOutputStream();
            var output = new PrintStream(bytes, true, StandardCharsets.UTF_8);
            var words = line.split("\t");
            Arrays.setAll(words, i -> words[i].equals("newest") ? newest : words[i]);
            var code = new K2JVMCompiler().exec(output, words);
            answers.write(bytes.toByteArray());
            answers.println();
            answers.println("\u0001" + code.name());
        }
    }
}
