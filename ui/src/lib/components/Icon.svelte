<script lang="ts" module>
  // Tabler Icons (MIT, see THIRD_PARTY_NOTICES.md), bundled so nothing is fetched.
  // Tabler has no hard drive; those two are drawn here in the same style.
  // Every icon in the app comes from here; add new ones to this list.
  import i_photos from '@tabler/icons/outline/photo.svg?raw';
  import i_card from '@tabler/icons/outline/device-sd-card.svg?raw';
  import i_drive from '../icons/hard-drive.svg?raw';
  import i_free from '../icons/hard-drive-minus.svg?raw';
  import i_help from '@tabler/icons/outline/help-circle.svg?raw';
  import i_settings from '@tabler/icons/outline/settings.svg?raw';
  import i_trash from '@tabler/icons/outline/trash.svg?raw';
  import i_folder from '@tabler/icons/outline/folder.svg?raw';
  import i_calendar from '@tabler/icons/outline/calendar.svg?raw';
  import i_zoom from '@tabler/icons/outline/zoom-in.svg?raw';
  import i_close from '@tabler/icons/outline/x.svg?raw';
  import i_left from '@tabler/icons/outline/chevron-left.svg?raw';
  import i_right from '@tabler/icons/outline/chevron-right.svg?raw';
  import i_down from '@tabler/icons/outline/chevron-down.svg?raw';
  import i_back from '@tabler/icons/outline/arrow-left.svg?raw';
  import i_check from '@tabler/icons/outline/check.svg?raw';
  import i_done from '@tabler/icons/outline/circle-check.svg?raw';
  import i_copy from '@tabler/icons/outline/copy.svg?raw';
  import i_select from '@tabler/icons/outline/checkbox.svg?raw';
  import i_play from '@tabler/icons/outline/player-play.svg?raw';
  import i_pause from '@tabler/icons/outline/player-pause.svg?raw';
  import i_stop from '@tabler/icons/outline/player-stop.svg?raw';
  import i_big from '@tabler/icons/outline/arrows-maximize.svg?raw';
  import i_small from '@tabler/icons/outline/arrows-minimize.svg?raw';
  import i_warning from '@tabler/icons/outline/alert-triangle.svg?raw';
  import i_minus from '@tabler/icons/outline/minus.svg?raw';
  import i_plus from '@tabler/icons/outline/plus.svg?raw';
  import i_place from '@tabler/icons/outline/map-pin.svg?raw';
  import i_video from '@tabler/icons/outline/movie.svg?raw';
  import i_camera from '@tabler/icons/outline/camera.svg?raw';
  import i_mail from '@tabler/icons/outline/mail.svg?raw';
  import i_saved from '@tabler/icons/outline/download.svg?raw';
  import i_undo from '@tabler/icons/outline/arrow-back-up.svg?raw';
  import i_eject from '@tabler/icons/outline/player-eject.svg?raw';
  import i_plan from '@tabler/icons/outline/list-check.svg?raw';
  import i_lock from '@tabler/icons/outline/lock.svg?raw';
  import i_question from '@tabler/icons/outline/question-mark.svg?raw';
  import i_update from '@tabler/icons/outline/circle-arrow-up.svg?raw';
  import i_search from '@tabler/icons/outline/search.svg?raw';
  import i_usb from '@tabler/icons/outline/usb.svg?raw';

  import i_info from '@tabler/icons/outline/info-circle.svg?raw';

  import i_folderNew from '@tabler/icons/outline/folder-plus.svg?raw';

  const ICONS = {
    folderNew: i_folderNew,
    info: i_info,
    photos: i_photos,
    card: i_card,
    drive: i_drive,
    free: i_free,
    help: i_help,
    settings: i_settings,
    trash: i_trash,
    folder: i_folder,
    calendar: i_calendar,
    zoom: i_zoom,
    close: i_close,
    left: i_left,
    right: i_right,
    down: i_down,
    back: i_back,
    check: i_check,
    done: i_done,
    copy: i_copy,
    select: i_select,
    play: i_play,
    pause: i_pause,
    stop: i_stop,
    big: i_big,
    small: i_small,
    warning: i_warning,
    minus: i_minus,
    plus: i_plus,
    place: i_place,
    video: i_video,
    camera: i_camera,
    mail: i_mail,
    saved: i_saved,
    undo: i_undo,
    eject: i_eject,
    plan: i_plan,
    lock: i_lock,
    question: i_question,
    update: i_update,
    search: i_search,
    usb: i_usb,
  };
  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  /** `size` in px; without it the icon follows the size of the text around it. */
  let { name, size }: { name: IconName; size?: number } = $props();
</script>

<span class="ico" style={size ? `width:${size}px;height:${size}px` : undefined} aria-hidden="true">{@html ICONS[name]}</span>

<style>
  .ico { display: inline-block; flex: none; width: 1.2em; height: 1.2em; vertical-align: -0.25em; line-height: 0; }
  .ico :global(svg) { width: 100%; height: 100%; }
</style>
