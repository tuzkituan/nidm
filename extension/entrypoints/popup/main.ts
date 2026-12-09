import { enabled, lastError } from '@/lib/nidm';

const toggle = document.querySelector<HTMLInputElement>('#enabled')!;
const error = document.querySelector<HTMLParagraphElement>('#error')!;

toggle.checked = await enabled.getValue();
toggle.addEventListener('change', () => void enabled.setValue(toggle.checked));

const message = await lastError.getValue();
if (message) {
  error.textContent = `Last attempt failed: ${message}. Is the NIDM app installed?`;
  error.hidden = false;
}
