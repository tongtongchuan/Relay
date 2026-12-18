import { problem, type desktop } from './desktop.ts'

export type ImageSource = File[] | 'clipboard' | { token: string }

export const imageLimit = 4
export const imageTypes = ['image/png', 'image/jpeg', 'image/webp']

function readImage(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    if (file.size > 2 * 1024 * 1024) return reject('imageLimit')
    if (!imageTypes.includes(file.type)) return reject('invalidImage')
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result))
    reader.onerror = reader.onabort = () => reject('missingImage')
    reader.readAsDataURL(file)
  })
}

// Import sequentially to avoid decoding several full-size pictures at once.
export async function importImages(source: ImageSource, count: number, host: Pick<typeof desktop, 'storeImage' | 'nativeImages'>) {
  const images: string[] = []
  try {
    if (Array.isArray(source)) {
      if (source.length + count > imageLimit) throw 'imageLimit'
      for (const file of source) images.push(await host.storeImage(await readImage(file)))
    } else {
      const loaded = await host.nativeImages(source)
      if (loaded.length + count > imageLimit) throw 'imageLimit'
      images.push(...loaded)
    }
    return { images }
  } catch (reason) {
    return { images, error: problem(reason) }
  }
}
