/*
 * TimedLoop.java — Standalone in-VM wall-timing probe for warmup and repeated
 * integer kernels. Pure java.lang/java.util; no Android dependencies.
 *
 * Unlike ComputeLoop, the clock is started and stopped inside the VM around
 * each kernel invocation, so ART startup and class loading are excluded from
 * the kernel times. The checksum is deterministic and each measured repetition
 * starts from the same seed, so repeated checksums must match.
 *
 * Run: java TimedLoop [warmupIters] [kernelIters] [reps]
 *      java TimedLoop 500000 5000000 3
 *
 * For ART/DEX use (javac --release 8, then D8 with --output and class files).
 * Existing ComputeLoop.java is intentionally left unchanged.
 */

import java.util.Arrays;
import java.util.Locale;

public class TimedLoop {

    static final int DEFAULT_WARMUP_ITERS = 500_000;
    static final int DEFAULT_KERNEL_ITERS = 5_000_000;
    static final int DEFAULT_REPS = 3;

    // Power of two so the kernel can mask instead of using a modulo.
    static final int DATA_LEN = 1024;
    static final int[] DATA = new int[DATA_LEN];

    static {
        // Fixed constants: deterministic initial data, no Random.
        for (int i = 0; i < DATA.length; i++) {
            DATA[i] = (i * 0x12345677) ^ (i * 0x7BB8);
        }
    }

    // Integer kernel: shift/rotate, array add, xor and multiply mixing.
    // Starts from a fixed seed each call so repeated measurements produce the
    // same checksum regardless of how many times or how long it ran.
    static long runKernel(int iterations, int[] data) {
        long checksum = 0x9E3779B97F4A7C15L;
        final int mask = data.length - 1;
        for (int k = 0; k < iterations; k++) {
            int idx = k & mask;
            long v = data[idx];
            v = (v << 13) | (v >>> 51);
            v += data[(idx + 1) & mask];
            v ^= (v >>> 7);
            v *= 0x5BD1ECE5L + k;
            checksum ^= v;
        }
        return checksum;
    }

    private static String ms(long nanos) {
        return String.format(Locale.ROOT, "%.3f", nanos / 1_000_000.0);
    }

    private static int parseArg(String[] args, int index, int fallback, int min, String name) {
        if (index >= args.length) {
            return fallback;
        }
        int value;
        try {
            value = Integer.parseInt(args[index]);
        } catch (NumberFormatException exc) {
            System.err.println("TimedLoop: " + name + " is not an integer: " + args[index]);
            System.exit(1);
            return fallback;
        }
        if (value < min) {
            System.err.println("TimedLoop: " + name + " must be >= " + min + ": " + value);
            System.exit(1);
        }
        return value;
    }

    public static void main(String[] args) {
        if (args.length > 3) {
            System.err.println("Usage: java TimedLoop [warmupIters] [kernelIters] [reps]");
            System.exit(1);
        }

        int warmupIters = parseArg(args, 0, DEFAULT_WARMUP_ITERS, 0, "warmupIters");
        int kernelIters = parseArg(args, 1, DEFAULT_KERNEL_ITERS, 1, "kernelIters");
        int reps = parseArg(args, 2, DEFAULT_REPS, 1, "reps");

        // Warmup: run the same kernel outside the measured samples.
        long warmupStart = System.nanoTime();
        long warmupChecksum = runKernel(warmupIters, DATA);
        long warmupNanos = System.nanoTime() - warmupStart;

        long[] samplesNanos = new long[reps];
        long[] repChecksums = new long[reps];
        for (int r = 0; r < reps; r++) {
            long start = System.nanoTime();
            long checksum = runKernel(kernelIters, DATA);
            long elapsed = System.nanoTime() - start;
            samplesNanos[r] = elapsed;
            repChecksums[r] = checksum;
        }

        boolean checksumMatch = true;
        for (int r = 1; r < reps; r++) {
            if (repChecksums[r] != repChecksums[0]) {
                checksumMatch = false;
            }
        }

        long[] sorted = Arrays.copyOf(samplesNanos, samplesNanos.length);
        Arrays.sort(sorted);
        long minNanos = sorted[0];
        long maxNanos = sorted[sorted.length - 1];
        long medianNanos;
        if ((sorted.length & 1) == 1) {
            medianNanos = sorted[sorted.length / 2];
        } else {
            int mid = sorted.length / 2;
            medianNanos = sorted[mid - 1] + (sorted[mid] - sorted[mid - 1]) / 2;
        }

        // Observations only after all timing is complete.
        System.out.println(
                "timedloop warmup_iters=" + warmupIters
                        + " kernel_iters=" + kernelIters
                        + " reps=" + reps
                        + " data_len=" + DATA_LEN);
        System.out.println(
                "warmup_ms=" + ms(warmupNanos)
                        + " warmup_ns=" + warmupNanos
                        + " warmup_checksum=" + Long.toHexString(warmupChecksum));
        for (int r = 0; r < reps; r++) {
            System.out.println(
                    "rep=" + (r + 1)
                            + " kernel_ms=" + ms(samplesNanos[r])
                            + " kernel_ns=" + samplesNanos[r]
                            + " rep_checksum=" + Long.toHexString(repChecksums[r]));
        }
        System.out.println(
                "median_ms=" + ms(medianNanos)
                        + " min_ms=" + ms(minNanos)
                        + " max_ms=" + ms(maxNanos)
                        + " checksum_match=" + checksumMatch);
        System.out.println("checksum=" + Long.toHexString(repChecksums[0]));
        if (!checksumMatch) throw new AssertionError("kernel checksums differ");
    }
}
