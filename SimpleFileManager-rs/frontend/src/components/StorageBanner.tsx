import { useEffect, useState } from 'react';
import { fetchStorageStatus, type StorageInfo } from '../api';
import { Icon } from './ui/Icon';

/**
 * A word about the disk, when there is one to say.
 *
 * The storage root is usually a disk of its own, and it can be
 * unplugged.  When it is, the path is still there -- an empty
 * directory on the system disk -- and a netdisk that looks empty is
 * the last thing anybody wants to see: it reads as "the files are
 * gone" rather than "the cable is out".
 *
 * So the banner says which of the two it is.  It does not block the
 * page: reading what is wrong does not need the disk.
 */
export function StorageBanner() {
  const [storage, setStorage] = useState<StorageInfo | null>(null);

  useEffect(() => {
    let alive = true;
    const check = () => {
      fetchStorageStatus()
        .then(body => { if (alive) setStorage(body.storage); })
        .catch(() => { if (alive) setStorage(null); });
    };
    check();
    // The disk can be plugged in or out while the page is open, so
    // this is asked again now and then.
    const timer = setInterval(check, 15000);
    return () => { alive = false; clearInterval(timer); };
  }, []);

  if (!storage || storage.status === 'ready') return null;

  const unplugged = storage.status === 'not_mounted';

  return (
    <div
      className={`border-b px-4 py-2.5 flex items-start gap-2.5 flex-shrink-0 ${
        unplugged ? 'bg-amber-50 border-amber-200' : 'bg-red-50 border-red-200'
      }`}
    >
      <Icon
        name={unplugged ? 'info' : 'alert'}
        size={16}
        className={`flex-shrink-0 mt-0.5 ${unplugged ? 'text-amber-600' : 'text-red-600'}`}
      />
      <div className="text-xs leading-relaxed min-w-0">
        <div className={`font-medium ${unplugged ? 'text-amber-900' : 'text-red-900'}`}>
          {unplugged ? '存储根所在的硬盘没有挂上' : '存储根不在了'}
        </div>
        <div className={unplugged ? 'text-amber-800' : 'text-red-800'}>
          {storage.detail}。文件还在盘上，没有丢。
          {unplugged
            ? '插回去就会自己好；在那之前不能上传、不能改，索引也停着（免得把索引当成文件删了）。'
            : '这个路径不见了，检查一下盘和挂载点。'}
        </div>
        <div className="text-slate-500 mt-0.5 font-mono break-all">
          {storage.path}
        </div>
      </div>
    </div>
  );
}
