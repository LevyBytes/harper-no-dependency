import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';

export type WeirpackArchive = {
	manifest: Record<string, unknown>;
	files: Map<string, string>;
};

const manifestFilename = 'manifest.json';

/** The limits Harper's Weirpack reader enforces, so a pack it would refuse is never exported. */
export const maxWeirpackFileBytes = 64 * 1024 * 1024;
export const maxWeirpackTotalBytes = 256 * 1024 * 1024;
export const maxWeirpackFiles = 65534;

/** Convert a Weirpack file system into a real Weirpack binary by compressing and serializing them into a byte array.
 *
 * For clarity on what a Weirpack is, read [the Weir documentation.](https://writewithharper.com/docs/weir#Weirpacks) */
export function packWeirpackFiles(files: Map<string, string>): Uint8Array {
	if (!files.has(manifestFilename)) {
		throw new Error('Weirpack is missing manifest.json');
	}
	if (files.size > maxWeirpackFiles) {
		throw new Error(`A Weirpack holds at most ${maxWeirpackFiles} files`);
	}

	const entries: Record<string, Uint8Array> = {};
	let total = 0;
	for (const [name, content] of files.entries()) {
		const bytes = strToU8(content);
		if (bytes.length > maxWeirpackFileBytes) {
			throw new Error(`${name} is larger than ${maxWeirpackFileBytes / 1024 / 1024} MiB`);
		}
		total += bytes.length;
		if (total > maxWeirpackTotalBytes) {
			throw new Error(
				`The Weirpack's files are larger than ${maxWeirpackTotalBytes / 1024 / 1024} MiB together`,
			);
		}
		entries[name] = bytes;
	}

	return zipSync(entries, { level: 6 });
}

/** Decompress and deserialize a Weirpack from a byte array. */
export function unpackWeirpackBytes(bytes: Uint8Array): WeirpackArchive {
	const archive = unzipSync(bytes);
	const manifestBytes = archive[manifestFilename];
	if (!manifestBytes) {
		throw new Error('Weirpack is missing manifest.json');
	}

	const manifestText = strFromU8(manifestBytes);
	const manifest = JSON.parse(manifestText);
	const files = new Map();
	files.set(manifestFilename, manifestText);

	const fileNames = Object.keys(archive);
	fileNames.sort();
	for (const name of fileNames) {
		const data = archive[name];
		if (!data || name === manifestFilename) {
			continue;
		}
		files.set(name, strFromU8(data));
	}

	return { manifest, files };
}
