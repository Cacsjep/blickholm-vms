// What the wizard and the view of a device share: the fields of how a device is reached, and trying again.
import { t } from '../../js/lang.js';

export const DRIVERS = ['onvif', 'rtsp'];

const PORT = { least: 1, most: 65535 };

const label = (key) => t(`action.device.set.${key}.label`);

/** Where a device is. */
export const placeFields = (driver) => [
  { key: 'address', kind: 'text', label: label('address'), placeholder: '192.0.2.20', needed: true },
  { key: 'port', kind: 'amount', label: label('port'), placeholder: t('device.port.usual'), ...PORT },
  ...(driver === 'rtsp' ? [{ key: 'path', kind: 'text', label: label('path'), placeholder: '/live', needed: true }] : []),
];

/** How the recording server signs in there. `isNew`: nothing is stored yet. */
export const loginFields = ({ isNew = false } = {}) => [
  { key: 'login', kind: 'text', label: label('login'), placeholder: t('device.login.none') },
  { key: 'password', kind: 'text', type: 'password', label: label('password'), placeholder: isNew ? '' : t('device.password.kept') },
];

export const nameField = ({ needed = true, placeholder } = {}) => ({ key: 'name', kind: 'text', label: label('name'), needed, placeholder });

export const addressing = (driver) => [nameField(), ...placeFields(driver), ...loginFields()];

/** The field an error belongs to. */
export const PLACES = {
  'name.invalid': 'name',
  'device.address_invalid': 'address',
  'device.address_taken': 'address',
  'device.password_needed': 'password',
  'device.login_needed': 'login',
  'login_name.invalid': 'login',
  'device.path_needed': 'path',
  'driver_key.invalid': 'path',
};

/** The recording server begins anew with a device that was off. There is no action of its own for it yet. */
export async function again(acts, device) {
  if (await acts.press('device.set', device, { is_on: false }, { quiet: true })) await acts.press('device.set', device, { is_on: true }, { quiet: true });
}
