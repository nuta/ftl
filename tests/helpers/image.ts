import * as fs from "node:fs";
import path from "node:path";

import { downloadContainerImage } from "../../system/linux/tools/download-container-image";
import { mkimagefs } from "../../system/linux/tools/mkimagefs";

const IMAGES_DIR = path.join(__dirname, "..", "..", "build", "images");

/** The timeout for downloading and building a disk image. */
export const IMAGE_BUILD_TIMEOUT = 300_000;

/**
 * Downloads a container image and build an imagefs disk.
 */
export async function buildImageDisk(image: string): Promise<string> {
    const arch = process.env.ARCH ?? "x64";
    const id = `${arch}_${image.replace(/[:/@]/g, "_")}`;
    const diskPath = path.join(IMAGES_DIR, `${id}.img`);
    if (fs.existsSync(diskPath)) {
        // Use the cached disk.
        return diskPath;
    }

    const layersDir = path.join(IMAGES_DIR, `${id}.layers`);
    await downloadContainerImage(image, layersDir);

    const layers = fs.readdirSync(layersDir).sort();
    const layerPaths = [];
    for (const layer of layers) {
        layerPaths.push(path.join(layersDir, layer));
    }

    const tmpPath = `${diskPath}.${process.pid}.tmp`;
    await mkimagefs(tmpPath, layerPaths);
    fs.renameSync(tmpPath, diskPath);

    fs.rmSync(layersDir, { recursive: true, force: true });
    return diskPath;
}
