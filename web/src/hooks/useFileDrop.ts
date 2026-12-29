import { useEffect, useRef, useState } from 'react'

function hasFiles(event: DragEvent): boolean {
  const types = event.dataTransfer?.types
  return Boolean(types && Array.from(types).includes('Files'))
}

/**
 * 页面级文件拖放：把文件拖进窗口任意位置即可松开上传。
 * 仅在挂载该 hook 的页面生效（目前是上传页）。
 */
export function useFileDrop(
  onFiles: (files: File[]) => void,
  enabled = true,
): boolean {
  const [dragging, setDragging] = useState(false)
  const depth = useRef(0)
  const callback = useRef(onFiles)
  callback.current = onFiles

  useEffect(() => {
    if (!enabled) return

    const onDragEnter = (event: DragEvent) => {
      if (!hasFiles(event)) return
      event.preventDefault()
      depth.current += 1
      setDragging(true)
    }
    const onDragOver = (event: DragEvent) => {
      if (!hasFiles(event)) return
      event.preventDefault()
      if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy'
    }
    const onDragLeave = (event: DragEvent) => {
      if (!hasFiles(event)) return
      depth.current = Math.max(0, depth.current - 1)
      if (depth.current === 0) setDragging(false)
    }
    const onDrop = (event: DragEvent) => {
      if (!hasFiles(event)) return
      event.preventDefault()
      depth.current = 0
      setDragging(false)
      const files = Array.from(event.dataTransfer?.files ?? [])
      if (files.length > 0) callback.current(files)
    }

    window.addEventListener('dragenter', onDragEnter)
    window.addEventListener('dragover', onDragOver)
    window.addEventListener('dragleave', onDragLeave)
    window.addEventListener('drop', onDrop)
    return () => {
      window.removeEventListener('dragenter', onDragEnter)
      window.removeEventListener('dragover', onDragOver)
      window.removeEventListener('dragleave', onDragLeave)
      window.removeEventListener('drop', onDrop)
    }
  }, [enabled])

  return dragging
}
