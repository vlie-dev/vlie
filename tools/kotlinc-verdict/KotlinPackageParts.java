// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

import org.jetbrains.kotlin.load.java.JvmAnnotationNames;
import org.jetbrains.kotlin.metadata.deserialization.BinaryVersion;
import org.jetbrains.kotlin.metadata.jvm.JvmModuleProtoBuf;
import org.jetbrains.kotlin.metadata.jvm.deserialization.ModuleMappingKt;
import org.jetbrains.kotlin.metadata.jvm.deserialization.PackageParts;
import org.jetbrains.org.objectweb.asm.AnnotationVisitor;
import org.jetbrains.org.objectweb.asm.ClassReader;
import org.jetbrains.org.objectweb.asm.ClassVisitor;
import org.jetbrains.org.objectweb.asm.Opcodes;

/** Indexes the actual Kotlin package parts in a fixture's loose class files. */
public final class KotlinPackageParts {
    private static final int FILE_FACADE = 2;
    private static final int MULTIFILE_CLASS_PART = 5;

    private record Version(List<Integer> words, boolean strict) {
        BinaryVersion compilerVersion() throws ReflectiveOperationException {
            // Kotlin 2.4 moved the JVM metadata version to the common package.
            Class<?> type;
            try {
                type = Class.forName("org.jetbrains.kotlin.metadata.jvm.deserialization.JvmMetadataVersion");
            } catch (ClassNotFoundException moved) {
                type = Class.forName("org.jetbrains.kotlin.metadata.deserialization.MetadataVersion");
            }
            int[] version = words.stream().mapToInt(Integer::intValue).toArray();
            return (BinaryVersion) type.getConstructor(int[].class, boolean.class)
                .newInstance(version, strict);
        }
    }

    /** Read only classfile metadata that identifies a package part. */
    private static final class Part extends ClassVisitor {
        String binaryName;
        String packageName = "";
        String facade = "";
        int kind;
        int flags;
        int[] metadataVersion = {};
        boolean hasPackageData;

        Part() {
            super(Opcodes.ASM9);
        }

        @Override public void visit(int version, int access, String name, String signature,
                                    String superclass, String[] interfaces) {
            binaryName = name;
        }

        @Override public AnnotationVisitor visitAnnotation(String descriptor, boolean visible) {
            if (!descriptor.equals("Lkotlin/Metadata;")) return null;
            return new AnnotationVisitor(Opcodes.ASM9) {
                @Override public void visit(String key, Object value) {
                    switch (key) {
                        case "k" -> { if (value instanceof Integer number) kind = number; }
                        case "mv" -> { if (value instanceof int[] words) metadataVersion = words; }
                        case "pn" -> { if (value instanceof String text) packageName = text; }
                        case "xs" -> { if (value instanceof String text) facade = text; }
                        case "xi" -> { if (value instanceof Integer number) flags = number; }
                    }
                }

                @Override public AnnotationVisitor visitArray(String key) {
                    if (key.equals("d1")) {
                        return new AnnotationVisitor(Opcodes.ASM9) {
                            @Override public void visit(String name, Object value) {
                                if (value instanceof String text && !text.isEmpty()) hasPackageData = true;
                            }
                        };
                    }
                    if (key.equals("mv")) {
                        return new AnnotationVisitor(Opcodes.ASM9) {
                            final List<Integer> words = new ArrayList<>();
                            @Override public void visit(String name, Object value) {
                                if (value instanceof Integer word) words.add(word);
                            }
                            @Override public void visitEnd() {
                                metadataVersion = words.stream().mapToInt(Integer::intValue).toArray();
                            }
                        };
                    }
                    return null;
                }
            };
        }

        boolean isPackagePart() {
            return (kind == FILE_FACADE || kind == MULTIFILE_CLASS_PART && !facade.isEmpty())
                && hasPackageData && metadataVersion.length >= 2 && metadataVersion.length <= 16;
        }

        String kotlinPackage() {
            if (!packageName.isEmpty()) return packageName;
            int slash = binaryName.lastIndexOf('/');
            return slash < 0 ? "" : binaryName.substring(0, slash).replace('/', '.');
        }

        Version version() {
            boolean strict = (flags & JvmAnnotationNames.METADATA_STRICT_VERSION_SEMANTICS_FLAG) != 0;
            return new Version(Arrays.stream(metadataVersion).boxed().toList(), strict);
        }
    }

    public static void main(String[] args) throws Exception {
        Path root = Path.of(args[0]);
        Path metadata = root.resolve("META-INF");
        if (Files.isDirectory(metadata)) {
            try (var files = Files.list(metadata)) {
                if (files.anyMatch(path -> path.getFileName().toString().endsWith(".kotlin_module"))) return;
            }
        }

        // The module index names actual compiled parts. It does not contain
        // declarations, so the compiler still reads every declaration from
        // the embedded class file and checks that file's metadata itself.
        Map<Version, Map<String, PackageParts>> groups = new LinkedHashMap<>();
        try (var files = Files.walk(root)) {
            for (Path path : files.filter(Files::isRegularFile)
                    .filter(file -> file.toString().endsWith(".class")).sorted().toList()) {
                Part part = new Part();
                try {
                    new ClassReader(Files.readAllBytes(path)).accept(part,
                        ClassReader.SKIP_CODE | ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
                } catch (IllegalArgumentException | IndexOutOfBoundsException invalidClass) {
                    // A fixture may deliberately contain damaged bytecode.
                    // Only valid, accessible class metadata supplies an index.
                    continue;
                }
                String relative = root.relativize(path).toString().replace(File.separatorChar, '/');
                if (!part.isPackagePart() || !relative.equals(part.binaryName + ".class")) continue;
                groups.computeIfAbsent(part.version(), key -> new TreeMap<>())
                    .computeIfAbsent(part.kotlinPackage(), PackageParts::new)
                    .addPart(part.binaryName, part.kind == MULTIFILE_CLASS_PART ? part.facade : null);
            }
        }

        int index = 0;
        for (var group : groups.entrySet()) {
            var module = JvmModuleProtoBuf.Module.newBuilder();
            for (PackageParts parts : group.getValue().values()) parts.addTo(module);
            Version version = group.getKey();
            // The mapping has the same version and strict-semantics flag as
            // the parts it indexes. Keep distinct metadata versions separate.
            byte[] bytes = ModuleMappingKt.serializeToByteArray(module.build(),
                version.compilerVersion(), version.strict() ? 1 : 0);
            Files.createDirectories(metadata);
            Files.write(metadata.resolve("vlie_embedded_" + index++ + ".kotlin_module"), bytes);
        }
    }
}
