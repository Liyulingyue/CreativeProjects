/**
 * Copying text to the clipboard.
 *
 * The modern way -- `navigator.clipboard` -- only exists in a secure
 * context: on https, or on localhost. Open the service by its address
 * on the local network (http://192.168.1.10:8000) and the browser
 * refuses to hand the page a clipboard at all: the property is simply
 * not there, and calling it throws.
 *
 * That is a perfectly ordinary way to use a machine on a shelf in
 * one's own house, so there has to be a way that works there too: the
 * old trick of a hidden text box and `execCommand`, which every
 * browser still answers to.
 */

/**
 * Put the text on the clipboard. Returns whether it worked.
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  const value = text || '';
  if (!value) return false;

  // The good way, where it exists.
  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(value);
      return true;
    }
  } catch {
    // Denied by the browser (no permission, no focus). Fall through to
    // the old way rather than giving up.
  }

  // The old way: a text box nobody can see, with the text in it, and
  // the browser told to copy it.
  let box: HTMLTextAreaElement | null = null;
  try {
    box = document.createElement('textarea');
    box.value = value;
    box.setAttribute('readonly', '');
    box.style.position = 'fixed';
    box.style.top = '0';
    box.style.left = '0';
    box.style.width = '1px';
    box.style.height = '1px';
    box.style.padding = '0';
    box.style.border = 'none';
    box.style.opacity = '0';
    document.body.appendChild(box);
    box.focus();
    box.select();
    if (box.setSelectionRange) box.setSelectionRange(0, value.length);
    const ok = document.execCommand('copy');
    return !!ok;
  } catch {
    return false;
  } finally {
    if (box && box.parentNode) box.parentNode.removeChild(box);
  }
}
