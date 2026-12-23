package com.ccrstech.openandroiddex.launcher;

import android.content.Context;

/** A closed list. URLs and digests belong to the same image, including on retry. */
enum LinuxDistro {
    UBUNTU("ubuntu", "Ubuntu 24.04 LTS", "apt install",
            ubuntu("arm64", "04207713ece899c3740823d33690441ad3a7f0ded1101aca744e2b0f37ac7ff2"),
            ubuntu("armhf", "991520b47f6586f38a78505cf016e300b6191bb8ff86a0723481ec23a37ab7f4"),
            ubuntu("amd64", "c1e67ef7b17a6300e136118bd1dc04725009cb376c1aad10abcf8cd453628d58")),
    TRIXIE("trixie", "Debian 13 (Trixie)", "apt install",
            debian("trixie", "657d5664bd8e7d6833fa48225b8110774cc17666",
                    "48fb00926fe468d83ca04ee6775f36350d17e0f328dfcb03aadb5de0c52ae3f6"),
            debian("trixie", "b0f3f8d58e227287884ef1a367c216e764de9de9",
                    "c720f3b38fb800619bf9fa0d867869c69ddd3a3f80e5316158c99a0cbe84f60f"),
            debian("trixie", "865e49bb5782df1fa4b4c4d8d474e3583b67bfda",
                    "40748add9f4f6f944f334cbfc286590d6e93f60fb06f6ee7ffa1b894080ad861")),
    BOOKWORM("bookworm", "Debian 12 (Bookworm)", "apt install",
            debian("bookworm", "657d5664bd8e7d6833fa48225b8110774cc17666",
                    "7f1aa0b5c351d0542b2066749ed47608e5873bcdd1fd14f4df6f0a05cac02f8e"),
            debian("bookworm", "b0f3f8d58e227287884ef1a367c216e764de9de9",
                    "dbe4636f037e07987ed4c9269c75a4aa8678e0b031a1905bc2239bdd57cdf136"),
            debian("bookworm", "865e49bb5782df1fa4b4c4d8d474e3583b67bfda",
                    "b1dd3d113aab1041fd80cc61d9db7ffbc058f756bf46fc149a0d9aa8b85935f4")),
    // 3.24 uses glycin/bwrap even for desktop icons. Android cannot create its namespaces.
    ALPINE("alpine", "Alpine Linux 3.23", "apk add",
            alpine("aarch64", "3f1bd6811370264cc363bb991ff15ac67621b239ea6e25ff2eb22af3d0641473"),
            alpine("armv7", "ef53a3a88f1a4d1ff7c3487b2d388ad55b192e3d59cb250e2e24731422a58c5c"),
            alpine("x86_64", "56e2810205c17a5dff78cdd7b2c2af4ccdef16f18d765d5bb0f527438b136676")),
    VOID("void", "Void Linux", "xbps-install",
            voidLinux("aarch64", "01a30f17ae06d4d5b322cd579ca971bc479e02cc284ec1e5a4255bea6bac3ce6"),
            voidLinux("armv7l", "1b8911b43c0dc35ad56c158e06a277ccf0cabe94dcdde4d5a05771a48a621edc"),
            voidLinux("x86_64", "3f48e6673ac5907a897d913c97eb96edbfb230162731b4016562c51b3b8f1876")),
    UNKNOWN("", "Linux", "", null, null, null);

    static LinuxDistro[] options() {
        return options(false);
    }

    /**
     * In the chooser's order, which begins with the one it picks by itself
     * ({@link #usual}). Without a desktop that is by size ({@link Linux#bareMb}).
     */
    static LinuxDistro[] options(boolean headless) {
        return headless ? new LinuxDistro[]{ALPINE, TRIXIE, BOOKWORM, UBUNTU, VOID}
                : new LinuxDistro[]{UBUNTU, TRIXIE, BOOKWORM, ALPINE, VOID};
    }

    /** Ubuntu has the most made for it. Without a desktop, the smallest there is. */
    static LinuxDistro usual(boolean headless) {
        return headless ? ALPINE : UBUNTU;
    }

    final String id, label;
    /** What installs a program, without the program's name. */
    final String add;
    private final Image arm64, arm32, x64;

    LinuxDistro(String id, String label, String add, Image arm64, Image arm32, Image x64) {
        this.id = id;
        this.label = label;
        this.add = add;
        this.arm64 = arm64;
        this.arm32 = arm32;
        this.x64 = x64;
    }

    /** What setting it up comes down to, for the home screen's terminal; "" for {@link #UNKNOWN}. */
    String command(boolean headless) {
        if (add.isEmpty()) return "";
        // Without a desktop there is one thing to fetch: the list of programs there are.
        if (headless) return this == ALPINE ? "apk update" : this == VOID ? "xbps-install -S" : "apt update";
        return add + " xfce4";
    }

    static final class Image {
        final String url, sha256;

        Image(String url, String sha256) {
            this.url = url;
            this.sha256 = sha256;
        }
    }

    Image image(String abi) {
        switch (abi) {
            case "arm64-v8a": return arm64;
            case "armeabi-v7a": return arm32;
            case "x86_64": return x64;
            default: return null;
        }
    }

    static LinuxDistro selected(Context ctx) {
        // Line 2 of the stored selection. Line 3, when there is one, says
        // Linux goes without a desktop (Linux.headless).
        String[] choice = Linux.selection(ctx).split("\n");
        if (choice.length < 2) return UBUNTU; // every pre-chooser install
        for (LinuxDistro d : values()) if (d.id.equals(choice[1])) return d;
        return UNKNOWN;
    }

    /**
     * {@link #offers(String)}, less the apps with windows where there is no
     * desktop to show them. And with Node.js on Debian, whose list has not had
     * it with a desktop: a web server is what many want a small Linux for, and
     * NodeSource's package is the one Ubuntu gets.
     */
    boolean offers(String id, boolean headless) {
        if (!headless) return offers(id);
        boolean debian = this == TRIXIE || this == BOOKWORM;
        return Linux.worksWithoutDesktop(id) && (offers(id)
                || debian && "nodejs".equals(id) && !"armeabi-v7a".equals(Linux.primaryAbi()));
    }

    boolean offers(String id) {
        if (this == UNKNOWN) return false;
        boolean arm32 = "armeabi-v7a".equals(Linux.primaryAbi());
        if (this == UBUNTU && !arm32) return true;
        if ("git".equals(id) || "gimp".equals(id)) return true;
        if (this == UBUNTU) return false;
        if ("firefox".equals(id)) return true;
        if ("chromium".equals(id)) return !arm32;
        // The Alpine ARMv7 package installs but even node --version crashes under PRoot.
        return !arm32 && (this == ALPINE || this == VOID) && "nodejs".equals(id);
    }

    @Override public String toString() { return label; }

    private static Image ubuntu(String arch, String sha) {
        return new Image("https://cdimage.ubuntu.com/ubuntu-base/releases/noble/release/"
                + "ubuntu-base-24.04.4-base-" + arch + ".tar.gz", sha);
    }

    // docker-library/official-images, Debian slim OCI layers, 20261123.
    private static Image debian(String suite, String commit, String sha) {
        return new Image("https://raw.githubusercontent.com/debuerreotype/docker-debian-artifacts/"
                + commit + "/" + suite + "/slim/oci/blobs/rootfs.tar.gz", sha);
    }

    private static Image alpine(String arch, String sha) {
        return new Image("https://dl-cdn.alpinelinux.org/alpine/v3.23/releases/" + arch
                + "/alpine-minirootfs-3.23.8-" + arch + ".tar.gz", sha);
    }

    private static Image voidLinux(String arch, String sha) {
        return new Image("https://repo-default.voidlinux.org/live/20250202/void-" + arch
                + "-ROOTFS-20250202.tar.xz", sha);
    }
}
